//! Manifest and publication ledger loading, recording, and validation.

use std::collections::BTreeMap;
use std::path::Path;

use pina_abi::MANIFEST_PATH;
use pina_abi::MigrationManifest;
use pina_abi::PUBLICATIONS_PATH;
use pina_abi::PendingPublication;
use pina_abi::PublicationLedger;
use pina_abi::PublicationReceipt;
use pina_abi::PublishedSchema;
use serde::Serialize;
use sha2::Digest as _;
use sha2::Sha256;

use super::MigrationError;
use super::check_project_migrations_using_manifest;
use super::storage::acquire_migration_lock;
use super::storage::hash_regular_file;
use super::storage::hex_digest;
use super::storage::read_bytes;
use super::storage::write_json_atomic;
use crate::project::Project;

/// Persist the exact ABI candidate before a persistent deployment starts.
///
/// Repeating the same attempt is idempotent. A different attempt is rejected
/// until the pending deployment is reconciled, because it may already be live.
pub fn begin_publication(
	start: &Path,
	cluster: &str,
	rpc_url: &str,
	program_id: &str,
	artifact: &Path,
	expected_artifact_digest: [u8; 32],
) -> Result<Option<PendingPublication>, MigrationError> {
	begin_publication_attempt(
		start,
		cluster,
		rpc_url,
		program_id,
		artifact,
		expected_artifact_digest,
	)
	.map(|attempt| attempt.map(|attempt| attempt.pending))
}

/// A pending publication reserved for one deployment attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicationAttempt {
	/// The pending record now stored in the publication ledger.
	pub pending: PendingPublication,
	/// Whether this attempt wrote the record, rather than resuming one that an
	/// earlier attempt left behind. Only a fresh record may be discarded when
	/// the deployment never starts, because a resumed one may already be live.
	pub fresh: bool,
}

/// Options controlling how a pending publication is recorded in `publications.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicationOptions {
	/// Whether this deployment freezes contract versions permanently.
	pub freezes: bool,
	/// Optional staged program buffer address (for multisig/Squads upgrades).
	pub buffer_address: Option<String>,
	/// Optional named environment from `pina.toml`.
	pub environment: Option<String>,
}

impl Default for PublicationOptions {
	fn default() -> Self {
		Self {
			freezes: true,
			buffer_address: None,
			environment: None,
		}
	}
}

/// Like [`begin_publication`], but also reports whether the pending record
/// was written by this attempt.
pub fn begin_publication_attempt(
	start: &Path,
	cluster: &str,
	rpc_url: &str,
	program_id: &str,
	artifact: &Path,
	expected_artifact_digest: [u8; 32],
) -> Result<Option<PublicationAttempt>, MigrationError> {
	begin_publication_attempt_with_options(
		start,
		cluster,
		rpc_url,
		program_id,
		artifact,
		expected_artifact_digest,
		&PublicationOptions::default(),
	)
}

#[derive(Clone, Copy)]
enum ManifestSnapshotExpectation<'a> {
	Unchecked,
	Expected(Option<&'a str>),
}

/// Persist the exact ABI candidate with explicit freeze, buffer, and
/// environment metadata before a deployment or buffer staging starts.
pub fn begin_publication_attempt_with_options(
	start: &Path,
	cluster: &str,
	rpc_url: &str,
	program_id: &str,
	artifact: &Path,
	expected_artifact_digest: [u8; 32],
	options: &PublicationOptions,
) -> Result<Option<PublicationAttempt>, MigrationError> {
	begin_publication_attempt_inner(
		start,
		cluster,
		rpc_url,
		program_id,
		artifact,
		expected_artifact_digest,
		options,
		ManifestSnapshotExpectation::Unchecked,
	)
}

/// Like [`begin_publication_attempt_with_options`], but additionally verifies
/// the on-disk `migrations/manifest.json` presence and SHA-256 against a
/// release bundle's pinned snapshot while holding the migration lock.
#[allow(clippy::too_many_arguments)]
pub(crate) fn begin_publication_attempt_for_release(
	start: &Path,
	cluster: &str,
	rpc_url: &str,
	program_id: &str,
	artifact: &Path,
	expected_artifact_digest: [u8; 32],
	options: &PublicationOptions,
	expected_manifest_sha256: Option<&str>,
) -> Result<Option<PublicationAttempt>, MigrationError> {
	begin_publication_attempt_inner(
		start,
		cluster,
		rpc_url,
		program_id,
		artifact,
		expected_artifact_digest,
		options,
		ManifestSnapshotExpectation::Expected(expected_manifest_sha256),
	)
}

#[allow(clippy::too_many_arguments)]
fn begin_publication_attempt_inner(
	start: &Path,
	cluster: &str,
	rpc_url: &str,
	program_id: &str,
	artifact: &Path,
	expected_artifact_digest: [u8; 32],
	options: &PublicationOptions,
	expected_manifest_sha256: ManifestSnapshotExpectation<'_>,
) -> Result<Option<PublicationAttempt>, MigrationError> {
	let project = Project::discover(start)?;
	let _lock = acquire_migration_lock(&project.program_dir)?;
	let publication_path = project.program_dir.join(PUBLICATIONS_PATH);
	let mut ledger = load_publication_ledger(&publication_path)?;
	let manifest_path = project.program_dir.join(MANIFEST_PATH);
	let manifest_source = if manifest_path.exists() {
		Some(read_bytes(&manifest_path)?)
	} else {
		None
	};
	if let ManifestSnapshotExpectation::Expected(expected_snapshot) = expected_manifest_sha256 {
		let actual_hex = manifest_source
			.as_deref()
			.map(|bytes| hex_digest(Sha256::digest(bytes).into()));
		if actual_hex.as_deref() != expected_snapshot {
			return Err(MigrationError::InvalidHistory(
				"checkout migration manifest no longer matches release bundle snapshot".to_owned(),
			));
		}
	}
	let manifest = manifest_source
		.as_deref()
		.map(|source| {
			pina_abi::decode_manifest(source).map_err(|reason| {
				MigrationError::InvalidDocument {
					path: manifest_path.clone(),
					reason,
				}
			})
		})
		.transpose()?;

	if let Some(existing) = &ledger.pending {
		let manifest = manifest.as_ref().ok_or_else(|| {
			MigrationError::InvalidHistory(
				"migration manifest disappeared during publication".to_owned(),
			)
		})?;
		validate_ledger_for_manifest(&ledger, manifest)?;
		let artifact_digest = hash_regular_file(artifact)?;
		if artifact_digest != expected_artifact_digest {
			return Err(MigrationError::PublicationArtifactChanged {
				path: artifact.to_path_buf(),
			});
		}
		// The ledger belongs to the manifest's program, so a pending record
		// only ever names that program.
		let can_attach_buffer =
			existing.buffer_address.is_none() && options.buffer_address.is_some();
		if manifest.program_id == program_id
			&& existing.cluster == cluster
			&& existing.rpc_url == rpc_url
			&& existing.executable_sha256 == hex_digest(artifact_digest)
			&& existing.freezes == options.freezes
			&& (existing.buffer_address == options.buffer_address || can_attach_buffer)
			&& existing.environment == options.environment
		{
			let pending = if can_attach_buffer {
				let mut updated = existing.clone();
				updated.buffer_address.clone_from(&options.buffer_address);
				ledger.pending = Some(updated.clone());
				validate_ledger_for_manifest(&ledger, manifest)?;
				write_json_atomic(&publication_path, &ledger)?;
				updated
			} else {
				existing.clone()
			};
			return Ok(Some(PublicationAttempt {
				pending,
				fresh: false,
			}));
		}
		return Err(MigrationError::PublicationPending {
			program_id: manifest.program_id.clone(),
			cluster: existing.cluster.clone(),
		});
	}

	let (statuses, validated_manifest) =
		check_project_migrations_using_manifest(&project, manifest)?;
	if statuses.is_empty() {
		return Ok(None);
	}
	let manifest = validated_manifest
		.expect("a successful migration check with contracts requires the already-loaded manifest");
	if manifest.program_id != program_id {
		return Err(MigrationError::PublicationProgramMismatch {
			deployed: program_id.to_owned(),
			manifest: manifest.program_id,
		});
	}
	validate_ledger_for_manifest(&ledger, &manifest)?;
	let artifact_digest = hash_regular_file(artifact)?;
	if artifact_digest != expected_artifact_digest {
		return Err(MigrationError::PublicationArtifactChanged {
			path: artifact.to_path_buf(),
		});
	}
	let mut versions = BTreeMap::new();
	let mut pins = BTreeMap::new();
	for status in statuses {
		let history = manifest
			.contracts
			.get(&status.identity)
			.expect("migration status must name a manifest contract");
		let latest = history
			.current_version()
			.expect("validated history always has a current version");
		versions.insert(status.identity.clone(), latest);
		if options.freezes {
			let history_pins: Vec<PublishedSchema> = history
				.versions
				.iter()
				.map(|version| PublishedSchema::from_version(version, &manifest.defined_types))
				.collect();
			pins.insert(status.identity, history_pins);
		}
	}
	let pending = PendingPublication {
		cluster: cluster.to_owned(),
		rpc_url: rpc_url.to_owned(),
		executable_sha256: hex_digest(artifact_digest),
		versions,
		pins,
		freezes: options.freezes,
		buffer_address: options.buffer_address.clone(),
		environment: options.environment.clone(),
	};
	ledger.pending = Some(pending.clone());
	validate_ledger_for_manifest(&ledger, &manifest)?;
	write_json_atomic(&publication_path, &ledger)?;
	Ok(Some(PublicationAttempt {
		pending,
		fresh: true,
	}))
}

/// Remove a pending record that this process wrote for a deployment that
/// provably never reached the network, such as when the deploy program could
/// not be started.
///
/// Only the exact pending record is removed. Any other ledger state, including
/// a different pending record, is left untouched and reported as `false`.
pub fn discard_unsent_publication(
	start: &Path,
	pending: &PendingPublication,
) -> Result<bool, MigrationError> {
	let project = Project::discover(start)?;
	let _lock = acquire_migration_lock(&project.program_dir)?;
	let publication_path = project.program_dir.join(PUBLICATIONS_PATH);
	let mut ledger = load_publication_ledger(&publication_path)?;
	if ledger.pending.as_ref() != Some(pending) {
		return Ok(false);
	}
	ledger.pending = None;
	write_json_atomic(&publication_path, &ledger)?;
	Ok(true)
}

/// Convert the matching pending deployment into an immutable receipt.
///
/// The pending record remains intact on every error so a remotely successful
/// deployment cannot become a mutable local draft.
pub fn record_publication(
	start: &Path,
	cluster: &str,
	rpc_url: &str,
	deployed_program_id: &str,
	artifact: &Path,
	expected_artifact_digest: [u8; 32],
) -> Result<Option<PublicationReceipt>, MigrationError> {
	let project = Project::discover(start)?;
	let _lock = acquire_migration_lock(&project.program_dir)?;
	let manifest_path = project.program_dir.join(MANIFEST_PATH);
	let manifest = load_manifest(&manifest_path)?.ok_or_else(|| {
		MigrationError::InvalidHistory(
			"migration manifest disappeared during publication".to_owned(),
		)
	})?;
	if manifest.program_id != deployed_program_id {
		return Err(MigrationError::PublicationProgramMismatch {
			deployed: deployed_program_id.to_owned(),
			manifest: manifest.program_id,
		});
	}
	let publication_path = project.program_dir.join(PUBLICATIONS_PATH);
	let mut ledger = load_publication_ledger(&publication_path)?;
	validate_ledger_for_manifest(&ledger, &manifest)?;
	let artifact_digest = hash_regular_file(artifact)?;
	if artifact_digest != expected_artifact_digest {
		return Err(MigrationError::PublicationArtifactChanged {
			path: artifact.to_path_buf(),
		});
	}
	let pending = ledger
		.pending
		.clone()
		.ok_or(MigrationError::MissingPendingPublication)?;
	if pending.cluster != cluster
		|| pending.rpc_url != rpc_url
		|| pending.executable_sha256 != hex_digest(artifact_digest)
	{
		return Err(MigrationError::MissingPendingPublication);
	}
	let receipt = commit_pending_into_ledger(&mut ledger, pending, false);
	validate_ledger_for_manifest(&ledger, &manifest)?;
	write_json_atomic(&publication_path, &ledger)?;
	Ok(Some(receipt))
}

/// Promote a pending publication (including a staged multisig buffer) into an
/// immutable receipt once the target program hash is verified on-chain.
///
/// Returns `Ok(None)` when the project has no pending publication recorded.
pub fn finalize_pending_publication(
	start: &Path,
	deployed_program_id: &str,
	expected_executable_sha256: &str,
) -> Result<Option<PublicationReceipt>, MigrationError> {
	finalize_pending_inner(start, None, deployed_program_id, expected_executable_sha256)
}

/// Promote a pending publication into an immutable receipt only when its
/// recorded `cluster`, `rpc_url`, `environment`, `program_id`, and
/// `executable_sha256` all match the verified on-chain target.
///
/// Returns `Ok(None)` when the project has no pending publication recorded.
pub fn finalize_pending_publication_for_target(
	start: &Path,
	cluster: &str,
	rpc_url: &str,
	environment: Option<&str>,
	deployed_program_id: &str,
	expected_executable_sha256: &str,
) -> Result<Option<PublicationReceipt>, MigrationError> {
	finalize_pending_inner(
		start,
		Some((cluster, rpc_url, environment)),
		deployed_program_id,
		expected_executable_sha256,
	)
}

fn finalize_pending_inner(
	start: &Path,
	expected_target: Option<(&str, &str, Option<&str>)>,
	deployed_program_id: &str,
	expected_executable_sha256: &str,
) -> Result<Option<PublicationReceipt>, MigrationError> {
	let project = Project::discover(start)?;
	let _lock = acquire_migration_lock(&project.program_dir)?;
	let publication_path = project.program_dir.join(PUBLICATIONS_PATH);
	let mut ledger = load_publication_ledger(&publication_path)?;
	let Some(pending) = ledger.pending.clone() else {
		return Ok(None);
	};
	let manifest_path = project.program_dir.join(MANIFEST_PATH);
	let manifest = load_manifest(&manifest_path)?.ok_or_else(|| {
		MigrationError::InvalidHistory(
			"migration manifest disappeared during publication".to_owned(),
		)
	})?;
	if manifest.program_id != deployed_program_id {
		return Err(MigrationError::PublicationProgramMismatch {
			deployed: deployed_program_id.to_owned(),
			manifest: manifest.program_id,
		});
	}
	validate_ledger_for_manifest(&ledger, &manifest)?;
	if pending.executable_sha256 != expected_executable_sha256 {
		return Err(MigrationError::MissingPendingPublication);
	}
	if let Some((cluster, rpc_url, environment)) = expected_target
		&& (pending.cluster != cluster
			|| pending.rpc_url != rpc_url
			|| pending.environment.as_deref() != environment)
	{
		return Err(MigrationError::MissingPendingPublication);
	}
	let receipt = commit_pending_into_ledger(&mut ledger, pending, false);
	validate_ledger_for_manifest(&ledger, &manifest)?;
	write_json_atomic(&publication_path, &ledger)?;
	Ok(Some(receipt))
}

fn commit_pending_into_ledger(
	ledger: &mut PublicationLedger,
	pending: PendingPublication,
	abandoned: bool,
) -> PublicationReceipt {
	if pending.freezes {
		for (contract, pins) in pending.pins {
			ledger.frozen.insert(contract, pins);
		}
	}
	let receipt = PublicationReceipt {
		rpc_url: pending.rpc_url,
		executable_sha256: pending.executable_sha256,
		versions: pending.versions,
		freezes: pending.freezes,
		abandoned,
		environment: pending.environment,
	};
	ledger.receipts.push(receipt.clone());
	ledger.pending = None;
	receipt
}

/// Outcome of reconciling a pending deployment.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ReconcileOutput {
	/// No deployment was pending, so there was nothing to reconcile.
	pub no_pending: bool,
	/// The pending deployment was converted into an abandoned receipt.
	pub abandoned: bool,
	/// Cluster of the pending deployment.
	pub cluster: Option<String>,
	/// RPC URL of the pending deployment.
	pub rpc_url: Option<String>,
	/// Program identity of the pending deployment.
	pub program_id: Option<String>,
	/// Executable digest the pending deployment planned to ship.
	pub executable_sha256: Option<String>,
}

/// Inspect or abandon an ambiguous pending deployment.
///
/// Without `abandon`, this reports the exact deployment that must be resumed:
/// rerunning the same cluster, RPC URL, program, and artifact reconciles the
/// pending record into a receipt. With `abandon`, the operator asserts the
/// deployment never went live or accepts the risk; the pending record becomes
/// an abandoned receipt that still freezes its pinned versions because the
/// remote outcome cannot be proven from the local ledger.
///
/// Hold the migration lock across inspection and abandonment so concurrent
/// publication commands cannot invalidate the manifest and ledger snapshot.
pub fn reconcile_publication(
	start: &Path,
	abandon: bool,
) -> Result<ReconcileOutput, MigrationError> {
	let project = Project::discover(start)?;
	let _lock = acquire_migration_lock(&project.program_dir)?;
	let publication_path = project.program_dir.join(PUBLICATIONS_PATH);
	let manifest_path = project.program_dir.join(MANIFEST_PATH);
	let manifest = load_manifest(&manifest_path)?.ok_or_else(|| {
		MigrationError::InvalidHistory(
			"migration manifest disappeared during reconciliation".to_owned(),
		)
	})?;
	let ledger = load_publication_ledger_for_manifest(&publication_path, &manifest)?;
	let Some(pending) = ledger.pending.clone() else {
		return Ok(ReconcileOutput {
			no_pending: true,
			abandoned: false,
			cluster: None,
			rpc_url: None,
			program_id: None,
			executable_sha256: None,
		});
	};

	if !abandon {
		return Ok(ReconcileOutput {
			no_pending: false,
			abandoned: false,
			cluster: Some(pending.cluster),
			rpc_url: Some(pending.rpc_url),
			program_id: Some(manifest.program_id),
			executable_sha256: Some(pending.executable_sha256),
		});
	}

	let mut ledger = ledger;
	let _ = commit_pending_into_ledger(&mut ledger, pending, true);
	validate_ledger_for_manifest(&ledger, &manifest)?;
	write_json_atomic(&publication_path, &ledger)?;
	Ok(ReconcileOutput {
		no_pending: false,
		abandoned: true,
		cluster: None,
		rpc_url: None,
		program_id: None,
		executable_sha256: None,
	})
}

/// Verify the ledger and every pin it holds against the checked-in manifest.
pub(super) fn validate_ledger_for_manifest(
	ledger: &PublicationLedger,
	manifest: &MigrationManifest,
) -> Result<(), MigrationError> {
	ledger.validate().map_err(MigrationError::InvalidHistory)?;
	for (key, pins) in &ledger.frozen {
		validate_pinned_history("frozen publication table", key, pins, manifest)?;
	}
	for (index, receipt) in ledger.receipts.iter().enumerate() {
		let label = format!("publication receipt {index}");
		for (key, &version) in &receipt.versions {
			validate_contract_version_exists(&label, key, version, manifest)?;
		}
	}
	if let Some(pending) = &ledger.pending {
		for (key, &version) in &pending.versions {
			validate_contract_version_exists("pending publication", key, version, manifest)?;
		}
		if pending.freezes {
			for (key, pins) in &pending.pins {
				validate_pinned_history("pending publication", key, pins, manifest)?;
			}
		}
	}
	Ok(())
}

fn validate_contract_version_exists(
	source: &str,
	key: &str,
	version: u32,
	manifest: &MigrationManifest,
) -> Result<(), MigrationError> {
	let history = manifest.contracts.get(key).ok_or_else(|| {
		MigrationError::InvalidHistory(format!("{source} names unknown contract `{key}`"))
	})?;
	let current_version = history.current_version().ok_or_else(|| {
		MigrationError::InvalidHistory(format!("contract `{key}` has no versions"))
	})?;
	if version > current_version {
		return Err(MigrationError::InvalidHistory(format!(
			"{source} claims future version {version} for `{key}`"
		)));
	}
	Ok(())
}

/// Verify every frozen contract that remains in `manifest` still matches its
/// pinned schema, process prefix, and transition hashes.
///
/// Used at the end of `create_migrations` after releasing unenveloped snapshots
/// and refreshing `manifest.defined_types`, so mutating a published `PinaPod`
/// enum fails closed without blocking snapshot release.
pub(super) fn validate_frozen_contracts_in_manifest(
	ledger: &PublicationLedger,
	manifest: &MigrationManifest,
) -> Result<(), MigrationError> {
	for (key, pins) in &ledger.frozen {
		if manifest.contracts.contains_key(key) {
			validate_pinned_history("frozen publication table", key, pins, manifest)?;
		}
	}
	if let Some(pending) = &ledger.pending
		&& pending.freezes
	{
		for (key, pins) in &pending.pins {
			if manifest.contracts.contains_key(key) {
				validate_pinned_history("pending publication", key, pins, manifest)?;
			}
		}
	}
	Ok(())
}

/// Verify every positional pin against the checked-in manifest.
///
/// Every pinned schema, wire-significant instruction process prefix, and
/// transition must still match the manifest. Rewriting a published schema,
/// mutating a published instruction's account slots, or altering a manual
/// transition therefore fails closed.
pub(super) fn validate_pinned_history(
	source: &str,
	key: &str,
	pins: &[PublishedSchema],
	manifest: &MigrationManifest,
) -> Result<(), MigrationError> {
	let highest = pins.len().checked_sub(1).ok_or_else(|| {
		MigrationError::InvalidHistory(format!("{source} pins no versions for `{key}`"))
	})? as u32;
	validate_contract_version_exists(source, key, highest, manifest)?;
	let history = &manifest.contracts[key];
	for (index, pin) in pins.iter().enumerate() {
		let version = &history.versions[index];
		let expected = PublishedSchema::from_version(version, &manifest.defined_types);
		if pin.schema_sha256 != expected.schema_sha256 {
			return Err(MigrationError::InvalidHistory(format!(
				"{source} pinned schema {} for `{key}` version {index}, but the manifest now \
				 records {}",
				pin.schema_sha256, expected.schema_sha256
			)));
		}
		if !pin.matches_process(version.process.as_ref()) {
			return Err(MigrationError::InvalidHistory(format!(
				"{source} pinned a different instruction process for `{key}` version {index}"
			)));
		}
		if pin.transition_sha256 != expected.transition_sha256 {
			return Err(MigrationError::InvalidHistory(format!(
				"{source} pinned a different transition implementation for `{key}` version {index}"
			)));
		}
	}
	Ok(())
}

pub(crate) fn load_manifest(path: &Path) -> Result<Option<MigrationManifest>, MigrationError> {
	if !path.exists() {
		return Ok(None);
	}
	let source = read_bytes(path)?;
	pina_abi::decode_manifest(&source)
		.map(Some)
		.map_err(|reason| {
			MigrationError::InvalidDocument {
				path: path.to_path_buf(),
				reason,
			}
		})
}

pub(super) fn load_publication_ledger(path: &Path) -> Result<PublicationLedger, MigrationError> {
	if !path.exists() {
		return Ok(PublicationLedger::default());
	}
	let source = read_bytes(path)?;
	pina_abi::decode_publication_ledger(&source).map_err(|reason| {
		MigrationError::InvalidDocument {
			path: path.to_path_buf(),
			reason,
		}
	})
}

/// Load the ledger and fail closed when advanced versions lost their pins.
///
/// Versions beyond zero only exist after a publication, so a manifest with
/// advanced versions and no ledger file means the publication evidence was
/// deleted or never committed. Treating that state as drafts would let
/// `pina migrations create` rewrite published history in place.
pub(super) fn load_publication_ledger_for_manifest(
	path: &Path,
	manifest: &MigrationManifest,
) -> Result<PublicationLedger, MigrationError> {
	let ledger = load_publication_ledger(path)?;
	if !path.exists()
		&& manifest
			.contracts
			.values()
			.any(|history| history.versions.len() > 1)
	{
		return Err(MigrationError::InvalidHistory(
			"the manifest records advanced versions but the publication ledger is missing; \
			 restore migrations/publications.json from version control because published history \
			 must stay pinned"
				.to_owned(),
		));
	}
	Ok(ledger)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn non_freezing_commit_and_pin_validation_errors_are_enforced() {
		let key = "instruction:1:00".to_owned();
		let schema = pina_abi::DataSchema::try_new(
			pina_abi::LayoutKind::Fixed,
			vec![pina_abi::FieldSchema {
				name: "amount".to_owned(),
				rust_type: "u64".to_owned(),
			}],
		)
		.expect("schema");
		let proc_a = pina_abi::ProcessContract {
			accounts: vec![pina_abi::ProcessAccount {
				name: "authority".to_owned(),
				writable: false,
				signer: true,
				optional: false,
				default_value: None,
				pda: None,
			}],
		};
		let proc_b = pina_abi::ProcessContract {
			accounts: vec![pina_abi::ProcessAccount {
				name: "authority".to_owned(),
				writable: true,
				signer: true,
				optional: false,
				default_value: None,
				pda: None,
			}],
		};
		let version_a = pina_abi::SchemaVersion {
			schema: schema.clone(),
			process: Some(proc_a),
			transition: None,
		};
		let version_b = pina_abi::SchemaVersion {
			schema,
			process: Some(proc_b),
			transition: None,
		};
		let pin_a = PublishedSchema::from_version(&version_a, &BTreeMap::new());

		// Non-freezing pending commit records a non-freezing receipt without populating `frozen`.
		let mut ledger = PublicationLedger::default();
		let pending_non_freezing = PendingPublication {
			cluster: "devnet".to_owned(),
			rpc_url: "https://api.devnet.solana.com".to_owned(),
			executable_sha256: "a".repeat(64),
			versions: BTreeMap::from([(key.clone(), 0)]),
			pins: BTreeMap::new(),
			freezes: false,
			buffer_address: None,
			environment: Some("devnet".to_owned()),
		};
		let receipt = commit_pending_into_ledger(&mut ledger, pending_non_freezing, false);
		assert!(!receipt.freezes);
		assert_eq!(receipt.environment.as_deref(), Some("devnet"));
		assert!(ledger.frozen.is_empty());

		// Build a manifest containing version_b so `pin_a` fails on process mismatch.
		let mut manifest = MigrationManifest::new(
			"11111111111111111111111111111111".to_owned(),
			pina_abi::MigrationVersionType::U8,
		);
		manifest.contracts.insert(
			key.clone(),
			pina_abi::ContractHistory {
				identity: pina_abi::ContractIdentity::from_key(&key).expect("key"),
				rust_name: "Transfer".to_owned(),
				envelope: true,
				versions: vec![version_b],
			},
		);

		// Empty pin list is rejected.
		assert!(validate_pinned_history("test", &key, &[], &manifest).is_err());

		// Process mismatch on a pinned instruction is rejected.
		let err = validate_pinned_history("test", &key, &[pin_a.clone()], &manifest)
			.expect_err("process mismatch must fail");
		assert!(err.to_string().contains("different instruction process"));

		// `validate_frozen_contracts_in_manifest` checks present pending pins and skips absent ones.
		let mut pending_ledger = PublicationLedger::default();
		pending_ledger.pending = Some(PendingPublication {
			cluster: "mainnet".to_owned(),
			rpc_url: "https://api.mainnet-beta.solana.com".to_owned(),
			executable_sha256: "b".repeat(64),
			versions: BTreeMap::from([(key.clone(), 0), ("instruction:1:01".to_owned(), 0)]),
			pins: BTreeMap::from([
				(
					key.clone(),
					vec![PublishedSchema::from_version(
						&manifest.contracts[&key].versions[0],
						&BTreeMap::new(),
					)],
				),
				("instruction:1:01".to_owned(), vec![pin_a]),
			]),
			freezes: true,
			buffer_address: None,
			environment: None,
		});
		assert!(validate_frozen_contracts_in_manifest(&pending_ledger, &manifest).is_ok());
	}

	#[test]
	fn begin_publication_attempt_for_release_verifies_manifest_snapshot_under_lock() {
		let dir = tempfile::tempdir().expect("tempdir");
		let root = dir.path();
		std::fs::create_dir_all(root.join("src")).expect("src dir");
		std::fs::write(
			root.join("Cargo.toml"),
			"[package]\nname = \"snap_prog\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\ncrate-type = [\"cdylib\", \"lib\"]\n",
		)
		.expect("Cargo.toml");
		std::fs::write(
			root.join("src/lib.rs"),
			"use pina::*;\ndeclare_id!(\"Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS\");\n",
		)
		.expect("lib.rs");
		let artifact = root.join("snap_prog.so");
		std::fs::write(&artifact, b"dummy-artifact").expect("artifact");
		let digest: [u8; 32] = Sha256::digest(b"dummy-artifact").into();
		let opts = PublicationOptions {
			freezes: true,
			buffer_address: None,
			environment: Some("devnet".to_owned()),
		};

		// Expected absent manifest passes when manifest.json does not exist.
		assert!(
			begin_publication_attempt_for_release(
				root,
				"devnet",
				"https://api.devnet.solana.com",
				"Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS",
				&artifact,
				digest,
				&opts,
				None,
			)
			.expect("absent manifest matches None")
			.is_none()
		);

		// Expected present manifest fails when manifest.json is absent.
		let err_missing = begin_publication_attempt_for_release(
			root,
			"devnet",
			"https://api.devnet.solana.com",
			"Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS",
			&artifact,
			digest,
			&opts,
			Some(&"a".repeat(64)),
		)
		.expect_err("missing manifest must fail");
		assert!(matches!(err_missing, MigrationError::InvalidHistory(_)));

		// Unexpected manifest appearing when None was expected fails closed.
		let manifest_path = root.join(MANIFEST_PATH);
		std::fs::create_dir_all(manifest_path.parent().expect("parent")).expect("migrations dir");
		std::fs::write(&manifest_path, b"{unexpected").expect("manifest");
		let err_unexpected = begin_publication_attempt_for_release(
			root,
			"devnet",
			"https://api.devnet.solana.com",
			"Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS",
			&artifact,
			digest,
			&opts,
			None,
		)
		.expect_err("unexpected manifest must fail");
		assert!(matches!(err_unexpected, MigrationError::InvalidHistory(_)));

		// Digest mismatch fails closed before decoding.
		let err_changed = begin_publication_attempt_for_release(
			root,
			"devnet",
			"https://api.devnet.solana.com",
			"Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS",
			&artifact,
			digest,
			&opts,
			Some(&"0".repeat(64)),
		)
		.expect_err("digest mismatch must fail");
		assert!(matches!(err_changed, MigrationError::InvalidHistory(_)));

		// Corrupt manifest with matching digest reaches decode_manifest error.
		let corrupt_sha = hex_digest(Sha256::digest(b"{unexpected").into());
		let err_corrupt = begin_publication_attempt_for_release(
			root,
			"devnet",
			"https://api.devnet.solana.com",
			"Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS",
			&artifact,
			digest,
			&opts,
			Some(&corrupt_sha),
		)
		.expect_err("corrupt manifest must fail decode");
		assert!(matches!(
			err_corrupt,
			MigrationError::InvalidDocument { .. }
		));
	}
}
