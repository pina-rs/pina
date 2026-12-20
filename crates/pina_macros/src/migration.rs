//! Shared migration-manifest integration for data-schema macros.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::SystemTime;

use heck::ToSnakeCase as _;
use pina_abi::AutomaticMovePlan;
use pina_abi::ContractHistory;
use pina_abi::ContractKind;
use pina_abi::DataSchema;
use pina_abi::DefinedTypeSchema;
use pina_abi::LayoutKind;
use pina_abi::MANIFEST_PATH;
use pina_abi::MigrationManifest;
use pina_abi::MigrationVersionType;
use pina_abi::MoveOp;
use pina_abi::PhysicalLayout;
use pina_abi::TransitionMode;
use quote::format_ident;
use quote::quote;
use syn::ItemStruct;

/// Frozen migration metadata resolved before framework fields are injected.
pub(crate) struct MigrationExpansion {
	pub(crate) current_version: u32,
	pub(crate) version_type: MigrationVersionType,
	pub(crate) discriminator_bytes: u8,
	pub(crate) discriminator_value: u64,
	pub(crate) history: ContractHistory,
	pub(crate) defined_types: BTreeMap<String, DefinedTypeSchema>,
	/// `../` segments locating the program directory from the crate that
	/// expands this declaration.
	pub(crate) manifest_prefix: String,
}

/// Snapshot metadata for an unenveloped instruction recorded in the manifest.
pub(crate) struct SnapshotExpansion {
	pub(crate) discriminator_bytes: u8,
	pub(crate) discriminator_value: u64,
	pub(crate) schema: DataSchema,
	pub(crate) defined_types: BTreeMap<String, DefinedTypeSchema>,
	pub(crate) manifest_prefix: String,
}

/// Resolution result for an `#[instruction]` declaration.
pub(crate) enum InstructionMigration {
	None,
	Snapshot(SnapshotExpansion),
	Envelope(Box<MigrationExpansion>),
}

/// Emit a compile-time `include_bytes!` dependency on `migrations/manifest.json`
/// so `rustc` tracks manifest edits without requiring a `build.rs` script.
pub(crate) fn manifest_dependency_tokens(manifest_prefix: &str) -> proc_macro2::TokenStream {
	let manifest_path =
		proc_macro2::Literal::string(&format!("/{manifest_prefix}migrations/manifest.json"));
	quote! {
		const _: &[u8] = include_bytes!(concat!(
			env!("CARGO_MANIFEST_DIR"),
			#manifest_path
		));
	}
}

/// Emit a compile-time manifest dependency when a checked-in
/// `migrations/manifest.json` was discovered.
pub(crate) fn manifest_dependency_tokens_for(
	discovered: Option<(PathBuf, String)>,
) -> proc_macro2::TokenStream {
	discovered.map_or_else(
		|| quote!(),
		|(_dir, prefix)| manifest_dependency_tokens(&prefix),
	)
}

/// Emit compile-time layout size assertions verifying the Rust struct matches
/// its manifest physical descriptor.
#[allow(
	clippy::cast_possible_truncation,
	reason = "validated schema sizes are well within host usize"
)]
fn layout_proof_tokens(
	crate_path: &syn::Path,
	struct_name: &syn::Ident,
	schema: &DataSchema,
	defined_types: &BTreeMap<String, DefinedTypeSchema>,
	discriminator_bytes: u8,
	version_bytes: usize,
) -> proc_macro2::TokenStream {
	let envelope = usize::from(discriminator_bytes).saturating_add(version_bytes);
	match schema.physical_with_defined(defined_types) {
		Ok(PhysicalLayout::Fixed { size, .. }) => {
			let expected_size = envelope.saturating_add(size as usize);
			quote! {
				const _: () = {
					::core::assert!(
						::core::mem::size_of::<<#struct_name as #crate_path::PinaPodFixed>::Zc>()
							== #expected_size
					);
				};
			}
		}
		Ok(PhysicalLayout::Compact {
			header_size,
			maximum_size,
			tail_alignment,
			..
		}) => {
			let header_size = envelope.saturating_add(header_size as usize);
			let maximum_size = envelope.saturating_add(maximum_size as usize);
			let tail_alignment = tail_alignment as usize;
			quote! {
				const _: () = {
					::core::assert!(<#struct_name as #crate_path::PinaPodCompact>::HEADER_SIZE == #header_size);
					::core::assert!(<#struct_name as #crate_path::PinaPodCompact>::MIN_SIZE == #header_size);
					::core::assert!(<#struct_name as #crate_path::PinaPodCompact>::MAX_SIZE == #maximum_size);
					::core::assert!(<#struct_name as #crate_path::PinaPodCompact>::TAIL_ALIGNMENT == #tail_alignment);
				};
			}
		}
		Err(_) => quote!(),
	}
}

/// Emit inline byte operations for one proven [`AutomaticMovePlan`].
fn emit_move_plan_tokens(
	plan: &AutomaticMovePlan,
	header_size: usize,
	buf: &syn::Ident,
) -> proc_macro2::TokenStream {
	if plan.ops.is_empty() {
		return quote!();
	}
	if let [MoveOp::Zero { dst, len }] = plan.ops.as_slice() {
		let abs_dst = header_size + *dst;
		let abs_end = abs_dst + *len;
		return match *len {
			1 => {
				quote! {
					if let ::core::option::Option::Some(__pina_byte) = #buf.get_mut(#abs_dst) {
						*__pina_byte = 0;
					}
				}
			}
			2 | 4 | 8 => {
				let width = *len;
				quote! {
					if let ::core::option::Option::Some(__pina_slice) = #buf.get_mut(#abs_dst..#abs_end)
						&& let ::core::result::Result::Ok(__pina_arr) =
							<&mut [u8; #width] as ::core::convert::TryFrom<&mut [u8]>>::try_from(
								__pina_slice,
							)
					{
						*__pina_arr = [0_u8; #width];
					}
				}
			}
			_ => {
				quote! {
					if let ::core::option::Option::Some(__pina_slice) = #buf.get_mut(#abs_dst..#abs_end) {
						__pina_slice.fill(0);
					}
				}
			}
		};
	}
	let working_size = plan.working_size();
	let required_end = header_size + working_size;
	let temp_decl = (plan.temp_bytes > 0).then(|| {
		let temp_bytes = plan.temp_bytes;
		quote!(let mut __pina_temp = [0_u8; #temp_bytes];)
	});
	let ops = plan.ops.iter().map(|op| {
		match *op {
			MoveOp::Copy { src, dst, len } => {
				let end = src + len;
				quote!(__pina_payload.copy_within(#src..#end, #dst);)
			}
			MoveOp::SaveToTemp {
				src,
				temp_offset,
				len,
			} => {
				let src_end = src + len;
				let temp_end = temp_offset + len;
				quote!(
					__pina_temp[#temp_offset..#temp_end]
						.copy_from_slice(&__pina_payload[#src..#src_end]);
				)
			}
			MoveOp::RestoreFromTemp {
				temp_offset,
				dst,
				len,
			} => {
				let temp_end = temp_offset + len;
				let dst_end = dst + len;
				quote!(
					__pina_payload[#dst..#dst_end]
						.copy_from_slice(&__pina_temp[#temp_offset..#temp_end]);
				)
			}
			MoveOp::Zero { dst, len: 1 } => {
				quote!(__pina_payload[#dst] = 0;)
			}
			MoveOp::Zero { dst, len: 2 } => {
				let next = dst + 1;
				quote! {
					__pina_payload[#dst] = 0;
					__pina_payload[#next] = 0;
				}
			}
			MoveOp::Zero { dst, len } => {
				let end = dst + len;
				quote!(__pina_payload[#dst..#end].fill(0);)
			}
		}
	});
	quote! {
		if let ::core::option::Option::Some(__pina_slice) =
			#buf.get_mut(#header_size..#required_end)
			&& let ::core::result::Result::Ok(__pina_payload) =
				<&mut [u8; #working_size] as ::core::convert::TryFrom<&mut [u8]>>::try_from(
					__pina_slice,
				)
		{
			#temp_decl
			#(#ops)*
		}
	}
}

impl SnapshotExpansion {
	pub(crate) fn implementation(
		&self,
		crate_path: &syn::Path,
		struct_name: &syn::Ident,
		discriminator: &syn::Path,
		variant: &syn::Ident,
	) -> proc_macro2::TokenStream {
		let discriminator_bytes = self.discriminator_bytes;
		let discriminator_value = self.discriminator_value;
		let manifest_dep = manifest_dependency_tokens(&self.manifest_prefix);
		let schema_sha256 = self.schema.sha256_with_defined(&self.defined_types);
		let layout_proof = layout_proof_tokens(
			crate_path,
			struct_name,
			&self.schema,
			&self.defined_types,
			self.discriminator_bytes,
			0,
		);

		quote! {
			#manifest_dep

			const _: () = {
				::core::assert!(#discriminator::BYTES == #discriminator_bytes as usize);
				::core::assert!(#discriminator::#variant as u64 == #discriminator_value);
			};

			#layout_proof

			impl #struct_name {
				/// Current ABI schema version recorded in `migrations/manifest.json`.
				pub const ABI_VERSION: u32 = 0;

				/// Canonical `pinaPodV2` SHA-256 of this contract's current wire schema.
				pub const SCHEMA_SHA256: &'static str = #schema_sha256;
			}
		}
	}
}

impl MigrationExpansion {
	/// Load and verify the checked-in contract bound to `item`.
	pub(crate) fn load(
		item: &ItemStruct,
		kind: ContractKind,
		layout: LayoutKind,
		manifest: &MigrationManifest,
		program_dir: &std::path::Path,
		manifest_prefix: &str,
	) -> syn::Result<Self> {
		let history = manifest
			.contract_for_source(kind, &item.ident.to_string())
			.map_err(|error| syn::Error::new_spanned(item, error))?;
		if !history.envelope {
			return Err(syn::Error::new_spanned(
				item,
				format!(
					"`{}` opts into migrations with the `migrations` token, but the migration \
					 manifest records it without a version envelope; run `pina migrations create`",
					item.ident
				),
			));
		}
		let current = history.current().ok_or_else(|| {
			syn::Error::new_spanned(item, "migration contract contains no current schema")
		})?;
		let source_schema =
			pina_abi::data_schema_with_defined(item, layout, &manifest.defined_types)
				.map_err(|error| syn::Error::new_spanned(item, error))?;
		verify_source_schema(item, &source_schema, &current.schema)?;
		if history.is_migrated() {
			verify_transition_files(item, program_dir, history)?;
		}
		let current_version = history
			.current_version()
			.ok_or_else(|| syn::Error::new_spanned(item, "migration history has no versions"))?;
		let discriminator_bytes = history.identity.discriminator_bytes;
		let discriminator_value = history
			.identity
			.discriminator_value()
			.map_err(|error| syn::Error::new_spanned(item, error))?;
		Ok(Self {
			current_version,
			version_type: manifest.version_type,
			discriminator_bytes,
			discriminator_value,
			history: history.clone(),
			defined_types: manifest.defined_types.clone(),
			manifest_prefix: manifest_prefix.to_owned(),
		})
	}

	pub(crate) fn has_historical_versions(&self) -> bool {
		self.current_version > 0
	}

	pub(crate) fn version_bytes(&self) -> usize {
		self.version_type.bytes()
	}

	pub(crate) fn version_type_tokens(&self) -> proc_macro2::TokenStream {
		version_type_tokens(self.version_type)
	}

	pub(crate) fn field(&self, patchable: bool) -> syn::Field {
		let bytes = self.version_bytes();
		let attribute = if patchable {
			quote!(#[pinapod(skip_accessor, skip_patch)])
		} else {
			quote!(#[pinapod(skip_accessor)])
		};
		syn::parse_quote! {
			#attribute
			migration_version: [u8; #bytes]
		}
	}

	pub(crate) fn implementation(
		&self,
		crate_path: &syn::Path,
		struct_name: &syn::Ident,
		discriminator: &syn::Path,
		variant: &syn::Ident,
	) -> proc_macro2::TokenStream {
		let version_type = self.version_type_tokens();
		let current = self.current_version;
		let discriminator_bytes = self.discriminator_bytes;
		let discriminator_value = self.discriminator_value;
		let manifest_dep = manifest_dependency_tokens(&self.manifest_prefix);
		let current_metadata = self.history.current().map(|version| {
			let schema_sha256 = version.schema.sha256_with_defined(&self.defined_types);
			let layout_proof = layout_proof_tokens(
				crate_path,
				struct_name,
				&version.schema,
				&self.defined_types,
				self.discriminator_bytes,
				self.version_bytes(),
			);
			quote! {
				#layout_proof

				impl #struct_name {
					/// Current ABI schema version recorded in `migrations/manifest.json`.
					pub const ABI_VERSION: u32 = #current;

					/// Canonical `pinaPodV2` SHA-256 of this contract's current wire schema.
					pub const SCHEMA_SHA256: &'static str = #schema_sha256;
				}
			}
		});

		quote! {
			#manifest_dep

			const _: () = {
				::core::assert!(#discriminator::BYTES == #discriminator_bytes as usize);
				::core::assert!(#discriminator::#variant as u64 == #discriminator_value);
			};

			#current_metadata

			impl #crate_path::HasMigrationVersion for #struct_name {
				type Version = #version_type;

				const CURRENT_VERSION: Self::Version = #current as #version_type;
			}
		}
	}

	pub(crate) fn write_zc_version(&self) -> proc_macro2::TokenStream {
		let current = self.current_version;
		let version_type = self.version_type_tokens();
		quote! {
			value.migration_version = (#current as #version_type).to_le_bytes();
		}
	}

	pub(crate) fn require_current(crate_path: &syn::Path) -> proc_macro2::TokenStream {
		quote! {
			<Self as #crate_path::HasMigrationVersion>::require_current_migration_version(data)?;
		}
	}

	pub(crate) fn write_current(crate_path: &syn::Path) -> proc_macro2::TokenStream {
		quote! {
			<Self as #crate_path::HasMigrationVersion>::write_current_migration_version(data)?;
		}
	}

	/// Generate historical instruction normalization and a process helper.
	pub(crate) fn instruction_implementation(
		&self,
		crate_path: &syn::Path,
		struct_name: &syn::Ident,
	) -> syn::Result<proc_macro2::TokenStream> {
		if self
			.history
			.versions
			.iter()
			.any(|version| version.schema.layout != LayoutKind::Fixed)
		{
			return Err(syn::Error::new_spanned(
				struct_name,
				"migration-aware instruction history must use fixed layouts",
			));
		}

		let header_size = usize::from(self.discriminator_bytes) + self.version_bytes();
		let versions = &self.history.versions;
		let current = self.current_version;
		let sizes = versions
			.iter()
			.map(|version| {
				version
					.schema
					.fixed_payload_size_with_defined(&self.defined_types)
					.and_then(|size| header_size.checked_add(size))
			})
			.collect::<Option<Vec<_>>>()
			.ok_or_else(|| {
				syn::Error::new_spanned(struct_name, "instruction migration size overflowed")
			})?;
		let current_size = *sizes
			.last()
			.ok_or_else(|| syn::Error::new_spanned(struct_name, "instruction history is empty"))?;
		let working_size = sizes.iter().copied().max().unwrap_or(current_size);
		let module_name = format_ident!(
			"__pina_{}_instruction_migrations",
			struct_name.to_string().to_snake_case(),
		);
		let transition_modules: Vec<_> = versions
			.iter()
			.enumerate()
			.skip(1)
			.filter_map(|(to, version)| {
				let transition = version
					.transition
					.as_ref()
					.expect("validated instruction history has adjacent transitions");
				if transition.mode != TransitionMode::Manual {
					return None;
				}
				let from = to - 1;
				let name = format_ident!("v{}_to_v{}", from, to);
				let (from_u32, to_u32) = (from as u32, to as u32);
				let relative = pina_abi::transition_path(&self.history.identity, from_u32, to_u32)
					.to_string_lossy()
					.replace('\\', "/");
				let include_path = format!("/{}{}", self.manifest_prefix, relative);
				let aliases = manual_transition_type_aliases(
					crate_path,
					struct_name,
					from_u32,
					to_u32,
					current,
					versions[from].schema.layout,
					version.schema.layout,
				);

				Some(quote! {
					pub(crate) mod #name {
						#aliases
						include!(concat!(env!("CARGO_MANIFEST_DIR"), #include_path));
					}
				})
			})
			.collect();
		let transition_mod_block = (!transition_modules.is_empty()).then(|| {
			quote! {
				#[allow(dead_code, clippy::trivially_copy_pass_by_ref)]
				mod #module_name {
					#(#transition_modules)*
				}
			}
		});
		let historical_structs = versions
			.iter()
			.enumerate()
			.take(versions.len().saturating_sub(1))
			.map(|(number, version)| {
				historical_struct(
					crate_path,
					struct_name,
					version,
					number as u32,
					self.discriminator_bytes,
					self.version_bytes(),
					&self.defined_types,
					&syn::Visibility::Inherited,
				)
			})
			.collect::<syn::Result<Vec<_>>>()?;
		let workspace_ident = format_ident!("workspace");
		let mut migration_arms = Vec::with_capacity(versions.len().saturating_sub(1));
		for number in 0..versions.len().saturating_sub(1) {
			let number = number as u32;
			let source_type = historical_struct_name(struct_name, number);
			if current - number > u32::from(MAX_INLINE_STEPS) {
				migration_arms.push(quote! {
					#number => Err(#crate_path::PinaProgramError::MigrationRequired.into()),
				});
				continue;
			}
			let mut calls = Vec::new();
			let mut cursor = number;
			while cursor < current {
				let next = cursor + 1;
				let transition = versions[next as usize]
					.transition
					.as_ref()
					.expect("validated history has adjacent transition");
				let (invoke, landed_version) = match transition.mode {
					TransitionMode::Automatic => {
						let collapsed = pina_abi::collapse_automatic_chain(
							versions,
							cursor,
							current,
							&self.defined_types,
						)
						.ok_or_else(|| {
							syn::Error::new_spanned(
								struct_name,
								format!(
									"could not synthesize automatic instruction transition from \
									 version {cursor}"
								),
							)
						})?;
						let step_start_size = sizes[cursor as usize];
						let ops = if cursor == number
							&& collapsed.plan.ops.iter().all(
								|op| matches!(op, MoveOp::Zero { dst, .. } if header_size + *dst >= step_start_size),
							) {
							quote!()
						} else {
							emit_move_plan_tokens(&collapsed.plan, header_size, &workspace_ident)
						};
						(ops, collapsed.to_version)
					}
					TransitionMode::Manual => {
						let transition_name = format_ident!("v{}_to_v{}", cursor, next);
						let step_source_size = sizes[cursor as usize];
						let destination_size = sizes[next as usize];
						let step_source_type = historical_struct_name(struct_name, cursor);
						let step_destination_type = if next == current {
							struct_name.clone()
						} else {
							historical_struct_name(struct_name, next)
						};
						let body = quote! {
							let mut __pina_src = [0_u8; #step_source_size];
							__pina_src.copy_from_slice(&workspace[..#step_source_size]);
							let __pina_from = <#step_source_type as #crate_path::PinaPodFixed>::read_exact(&__pina_src)
								.map_err(|_| #crate_path::ProgramError::InvalidInstructionData)?;
							let __pina_disc = __pina_from.discriminator;
							<#step_destination_type as #crate_path::PinaPodFixed>::initialize(
								&mut workspace[..#destination_size],
								|__pina_to| {
									__pina_to.discriminator = __pina_disc;
									if #module_name::#transition_name::migrate(__pina_from, __pina_to) {
										::core::result::Result::Ok(())
									} else {
										::core::result::Result::Err(#crate_path::PinaPodError::InvalidValue)
									}
								},
							)
							.map_err(|_| #crate_path::ProgramError::InvalidInstructionData)?;
						};
						(body, next)
					}
				};
				let destination_size = sizes[landed_version as usize];
				let validate = if landed_version == current {
					quote! {
						<#struct_name as #crate_path::PinaPodFixed>::validate_exact(
							&workspace[..#destination_size],
						)
						.map_err(|_| #crate_path::ProgramError::InvalidInstructionData)?;
					}
				} else {
					let destination_type = historical_struct_name(struct_name, landed_version);
					quote! {
						<#destination_type as #crate_path::PinaPodFixed>::validate_exact(
							&workspace[..#destination_size],
						)
						.map_err(|_| #crate_path::ProgramError::InvalidInstructionData)?;
					}
				};
				calls.push(quote! {
					#invoke
					#validate
				});
				cursor = landed_version;
			}
			let source_size = sizes[number as usize];
			let zero_tail = (source_size < working_size).then(|| {
				quote! {
					workspace[#source_size..#working_size].fill(0);
				}
			});
			migration_arms.push(quote! {
				#number => {
					<#source_type as #crate_path::PinaPodFixed>::validate_exact(data)
						.map_err(|_| #crate_path::ProgramError::InvalidInstructionData)?;
					workspace[..#source_size].copy_from_slice(data);
					#zero_tail
					#(#calls)*
					Ok(())
				}
			});
		}
		let allow_large_stack = crate::support::host_allow_large_stack_frames();
		let max_inline = current.min(u32::from(MAX_INLINE_STEPS)) as u16;
		let consumer_impl = quote! {
			#allow_large_stack
			impl #struct_name {
				/// Normalize historical instruction data and run a current-data
				/// handler with the version the client wrote.
				pub fn with_current_instruction_data<R>(
					data: &[u8],
					handler: impl FnOnce(
						&[u8],
						<Self as #crate_path::HasMigrationVersion>::Version,
					) -> Result<R, #crate_path::ProgramError>,
				) -> Result<R, #crate_path::ProgramError> {
					#crate_path::__with_current_instruction_data::<Self, R, #working_size>(
						data,
						handler,
					)
				}

				/// Normalize historical data before invoking the current account
				/// process through `ProcessAccountInfos::process_from_version`.
				pub fn process_versioned<'accounts, A>(
					accounts: A,
					data: &[u8],
				) -> #crate_path::ProgramResult
				where
					A: #crate_path::ProcessAccountInfos<'accounts>,
				{
					Self::with_current_instruction_data(data, |current, source_version| {
						accounts.process_from_version(
							current,
							<<Self as #crate_path::HasMigrationVersion>::Version as #crate_path::MigrationVersion>::into_u32(source_version),
						)
					})
				}
			}
		};

		Ok(quote! {
			#transition_mod_block

			#(#historical_structs)*

			const _: () = assert!(
				#working_size <= #crate_path::MAX_MIGRATION_WORKSPACE,
				concat!(
					"migration workspace for ",
					stringify!(#struct_name),
					" exceeds the SBF stack budget; reduce the payload or field count",
				),
			);

			#allow_large_stack
			impl #crate_path::MigratableInstruction for #struct_name {
				const CURRENT_SIZE: usize = #current_size;
				const WORKING_SIZE: usize = #working_size;
				const MAX_INLINE_STEPS: u16 = #max_inline;

				fn migrate_stale_instruction(
					data: &[u8],
					workspace: &mut [u8],
				) -> #crate_path::ProgramResult {
					if workspace.len() < #working_size
						|| !<Self as #crate_path::HasDiscriminator>::matches_discriminator(data)
					{
						return Err(#crate_path::ProgramError::InvalidInstructionData);
					}
					let stored =
						<Self as #crate_path::HasMigrationVersion>::read_migration_version(data)?;
					let stored = <<Self as #crate_path::HasMigrationVersion>::Version as #crate_path::MigrationVersion>::into_u32(stored);
					match stored {
						#(#migration_arms)*
						_ => Err(#crate_path::PinaProgramError::InvalidMigrationVersion.into()),
					}
				}

				fn validate_current_instruction(data: &[u8]) -> #crate_path::ProgramResult {
					if data.len() != #current_size
						|| !<Self as #crate_path::HasDiscriminator>::matches_discriminator(data)
					{
						return Err(#crate_path::ProgramError::InvalidInstructionData);
					}
					<Self as #crate_path::HasMigrationVersion>::require_current_migration_version(data)?;
					<Self as #crate_path::PinaPodFixed>::validate_exact(data)
						.map_err(|_| #crate_path::ProgramError::InvalidInstructionData)
				}
			}

			#consumer_impl
		})
	}

	/// Generate an allocator-free in-place implementation for an account history.
	/// Manual transitions use the same preflighted, infallible runtime boundary
	/// as synthesized automatic transitions.
	pub(crate) fn account_implementation(
		&self,
		crate_path: &syn::Path,
		struct_name: &syn::Ident,
		visibility: &syn::Visibility,
	) -> syn::Result<Option<proc_macro2::TokenStream>> {
		let versioned_view =
			self.versioned_view_implementation(crate_path, struct_name, visibility);

		if self
			.history
			.versions
			.iter()
			.any(|version| version.schema.layout != LayoutKind::Fixed)
		{
			let implementation =
				self.variable_account_implementation(crate_path, struct_name, visibility)?;

			return Ok(Some(quote! {
				#implementation
				#versioned_view
			}));
		}

		let header_size = usize::from(self.discriminator_bytes) + self.version_bytes();
		let versions = &self.history.versions;
		let current = self.current_version;
		let current_size = versions
			.last()
			.and_then(|version| {
				version
					.schema
					.fixed_payload_size_with_defined(&self.defined_types)
			})
			.and_then(|size| header_size.checked_add(size))
			.ok_or_else(|| {
				syn::Error::new_spanned(struct_name, "current fixed migration size overflowed")
			})?;
		let sizes = versions
			.iter()
			.map(|version| {
				version
					.schema
					.fixed_payload_size_with_defined(&self.defined_types)
					.and_then(|size| header_size.checked_add(size))
			})
			.collect::<Option<Vec<_>>>()
			.ok_or_else(|| {
				syn::Error::new_spanned(struct_name, "historical fixed migration size overflowed")
			})?;
		let module_name = format_ident!(
			"__pina_{}_account_migrations",
			struct_name.to_string().to_snake_case(),
		);
		let transition_modules: Vec<_> = versions
			.iter()
			.enumerate()
			.skip(1)
			.filter_map(|(to, version)| {
				let transition = version
					.transition
					.as_ref()
					.expect("validated history has every adjacent transition");
				if transition.mode != TransitionMode::Manual {
					return None;
				}
				let from = to - 1;
				let name = format_ident!("v{}_to_v{}", from, to);
				let (from_u32, to_u32) = (from as u32, to as u32);
				let relative = pina_abi::transition_path(&self.history.identity, from_u32, to_u32)
					.to_string_lossy()
					.replace('\\', "/");
				let include_path = format!("/{}{}", self.manifest_prefix, relative);
				let typed = sizes[from] <= pina_abi::MAX_MIGRATION_WORKSPACE;
				let aliases = typed.then(|| {
					manual_transition_type_aliases(
						crate_path,
						struct_name,
						from_u32,
						to_u32,
						current,
						versions[from].schema.layout,
						version.schema.layout,
					)
				});

				Some(quote! {
					pub(crate) mod #name {
						#aliases
						include!(concat!(env!("CARGO_MANIFEST_DIR"), #include_path));
					}
				})
			})
			.collect();
		let transition_mod_block = (!transition_modules.is_empty()).then(|| {
			quote! {
				#[allow(dead_code, clippy::trivially_copy_pass_by_ref)]
				mod #module_name {
					#(#transition_modules)*
				}
			}
		});
		let historical_structs = versions
			.iter()
			.enumerate()
			.take(versions.len().saturating_sub(1))
			.map(|(number, version)| {
				historical_struct(
					crate_path,
					struct_name,
					version,
					number as u32,
					self.discriminator_bytes,
					self.version_bytes(),
					&self.defined_types,
					visibility,
				)
			})
			.collect::<syn::Result<Vec<_>>>()?;
		let dest_ident = format_ident!("destination");
		let mut planner_arms = Vec::with_capacity(versions.len().saturating_sub(1));
		let mut apply_arms = Vec::with_capacity(versions.len().saturating_sub(1));
		let use_u8_plan = u8::try_from(versions.len().saturating_mul(2)).is_ok();
		let plan_ty = if use_u8_plan { quote!(u8) } else { quote!(u32) };
		let plan_lit = |id: u32| -> proc_macro2::TokenStream {
			if use_u8_plan {
				let id_u8 = id as u8;
				quote!(#id_u8)
			} else {
				quote!(#id)
			}
		};
		let mut next_plan_id = 0_u32;
		for number in 0..versions.len().saturating_sub(1) {
			let number_u32 = number as u32;
			let next = number_u32 + 1;
			let historical = historical_struct_name(struct_name, number_u32);
			let step_source_size = sizes[number];
			let next_size = sizes[number + 1];
			let next_working_size = step_source_size.max(next_size);
			let transition = versions[number + 1]
				.transition
				.as_ref()
				.expect("validated history has adjacent transition");

			if transition.mode == TransitionMode::Automatic {
				let single = pina_abi::collapse_automatic_chain(
					versions,
					number_u32,
					next,
					&self.defined_types,
				)
				.ok_or_else(|| {
					syn::Error::new_spanned(
						struct_name,
						format!(
							"could not synthesize automatic account transition v{number_u32} -> \
							 v{next}"
						),
					)
				})?;
				let single_id = plan_lit(next_plan_id);
				next_plan_id += 1;
				let single_body = emit_move_plan_tokens(&single.plan, header_size, &dest_ident);
				apply_arms.push(quote! {
					#single_id => { #single_body }
				});
				let full = pina_abi::collapse_automatic_chain(
					versions,
					number_u32,
					current,
					&self.defined_types,
				)
				.unwrap_or(single);
				if full.to_version > next {
					let full_to = full.to_version;
					let full_steps_u32 = full_to - number_u32;
					#[allow(
						clippy::cast_possible_truncation,
						reason = "manifest version counts fit inside u16 step spans"
					)]
					let full_steps = full_steps_u32 as u16;
					let full_dest_size = sizes[full_to as usize];
					let full_working_size = step_source_size.max(full_dest_size);
					let full_id = plan_lit(next_plan_id);
					next_plan_id += 1;
					let full_body = emit_move_plan_tokens(&full.plan, header_size, &dest_ident);
					apply_arms.push(quote! {
						#full_id => { #full_body }
					});
					planner_arms.push(quote! {
						#number_u32 => {
							<#historical as #crate_path::PinaPodFixed>::read_exact(data)
								.map_err(|_| #crate_path::ProgramError::InvalidAccountData)?;
							if u32::from(max_steps) >= #full_steps_u32 {
								#crate_path::AccountMigrationPlan::try_with_working_size(
									#number_u32,
									#full_to,
									#full_dest_size,
									#full_working_size,
									#full_steps,
									#full_id,
								)
							} else {
								#crate_path::AccountMigrationPlan::try_with_working_size(
									#number_u32,
									#next,
									#next_size,
									#next_working_size,
									1_u16,
									#single_id,
								)
							}
						}
					});
				} else {
					planner_arms.push(quote! {
						#number_u32 => {
							<#historical as #crate_path::PinaPodFixed>::read_exact(data)
								.map_err(|_| #crate_path::ProgramError::InvalidAccountData)?;
							#crate_path::AccountMigrationPlan::try_with_working_size(
								#number_u32,
								#next,
								#next_size,
								#next_working_size,
								1_u16,
								#single_id,
							)
						}
					});
				}
			} else {
				let manual_id = plan_lit(next_plan_id);
				next_plan_id += 1;
				planner_arms.push(quote! {
					#number_u32 => {
						<#historical as #crate_path::PinaPodFixed>::read_exact(data)
							.map_err(|_| #crate_path::ProgramError::InvalidAccountData)?;
						#crate_path::AccountMigrationPlan::try_with_working_size(
							#number_u32,
							#next,
							#next_size,
							#next_working_size,
							1_u16,
							#manual_id,
						)
					}
				});
				let transition_name = format_ident!("v{}_to_v{}", number_u32, next);
				if step_source_size <= pina_abi::MAX_MIGRATION_WORKSPACE {
					let step_source_type = historical_struct_name(struct_name, number_u32);
					let step_dest_type = if next == current {
						struct_name.clone()
					} else {
						historical_struct_name(struct_name, next)
					};
					apply_arms.push(quote! {
						#manual_id => {
							let mut __pina_src = [0_u8; #step_source_size];
							let Some(__pina_src_slice) = destination.get(..#step_source_size) else {
								return;
							};
							__pina_src.copy_from_slice(__pina_src_slice);
							let Ok(__pina_from) = <#step_source_type as #crate_path::PinaPodFixed>::read_exact(&__pina_src) else {
								return;
							};
							let __pina_disc = __pina_from.discriminator;
							let Some(__pina_dst) = destination.get_mut(..#next_size) else {
								return;
							};
							let _ = <#step_dest_type as #crate_path::PinaPodFixed>::initialize(__pina_dst, |__pina_to| {
								__pina_to.discriminator = __pina_disc;
								#module_name::#transition_name::migrate(__pina_from, __pina_to);
								::core::result::Result::Ok(())
							});
						}
					});
				} else {
					apply_arms.push(quote! {
						#manual_id => #module_name::#transition_name::migrate(destination),
					});
				}
			}
		}
		let historical_validation_arms = versions
			.iter()
			.enumerate()
			.skip(1)
			.take(versions.len().saturating_sub(2))
			.map(|(number, _version)| {
				let number = number as u32;
				let size = sizes[number as usize];
				let historical = historical_struct_name(struct_name, number);
				quote! {
					#number => {
						if data.len() != #size {
							return Err(#crate_path::ProgramError::InvalidAccountData);
						}
						<#historical as #crate_path::PinaPodFixed>::validate_exact(data)
							.map_err(|_| #crate_path::ProgramError::InvalidAccountData)
					}
				}
			});
		let max_inline = current.min(u32::from(MAX_INLINE_STEPS)) as u16;
		// Destination validation runs before the version marker is committed,
		// so the current arm must validate structurally without the migration
		// envelope check that `PinaAccount::validate_account_data` enforces.
		#[cfg(feature = "validation")]
		let current_destination_validation = quote! {
			#current => {
				if data.len() != #current_size {
					return Err(#crate_path::ProgramError::InvalidAccountData);
				}
				let value = <Self as #crate_path::PinaPodFixed>::read_exact(data)
					.map_err(|_| #crate_path::ProgramError::InvalidAccountData)?;
				<Self as #crate_path::PinaAccount>::validate_account_value(value)
			}
		};
		#[cfg(not(feature = "validation"))]
		let current_destination_validation = quote! {
			#current => {
				if data.len() != #current_size {
					return Err(#crate_path::ProgramError::InvalidAccountData);
				}
				<Self as #crate_path::PinaPodFixed>::validate_exact(data)
					.map_err(|_| #crate_path::ProgramError::InvalidAccountData)
			}
		};

		let allow_large_stack = crate::support::host_allow_large_stack_frames();

		Ok(Some(quote! {
			#transition_mod_block

			#(#historical_structs)*

			#allow_large_stack
			impl #crate_path::MigratableAccount for #struct_name {
				type Plan = #plan_ty;

				const MAX_INLINE_STEPS: u16 = #max_inline;

				fn plan_migration(
					data: &[u8],
				) -> Result<#crate_path::AccountMigrationPlan<Self::Plan>, #crate_path::ProgramError> {
					Self::plan_migration_bounded(data, 1)
				}

				fn plan_migration_bounded(
					data: &[u8],
					max_steps: u16,
				) -> Result<#crate_path::AccountMigrationPlan<Self::Plan>, #crate_path::ProgramError> {
					if max_steps == 0 {
						return Err(#crate_path::PinaProgramError::MigrationUnavailable.into());
					}
					if !<Self as #crate_path::HasDiscriminator>::matches_discriminator(data) {
						return Err(#crate_path::ProgramError::InvalidAccountData);
					}
					let stored = <Self as #crate_path::HasMigrationVersion>::read_migration_version(data)?;
					let stored = <<Self as #crate_path::HasMigrationVersion>::Version as #crate_path::MigrationVersion>::into_u32(stored);
					match stored {
						#(#planner_arms)*
						_ => Err(#crate_path::PinaProgramError::InvalidMigrationVersion.into()),
					}
				}

				fn apply_migration(plan: Self::Plan, destination: &mut [u8]) {
					let _ = &destination;
					match plan {
						#(#apply_arms)*
						_ => {}
					}
				}

				fn validate_migration_destination(
					version: u32,
					data: &[u8],
				) -> #crate_path::ProgramResult {
					if !<Self as #crate_path::HasDiscriminator>::matches_discriminator(data) {
						return Err(#crate_path::ProgramError::InvalidAccountData);
					}
					match version {
						#(#historical_validation_arms)*
						#current_destination_validation
						_ => Err(#crate_path::PinaProgramError::InvalidMigrationVersion.into()),
					}
				}
			}

			#versioned_view
		}))
	}

	/// Generate the read-only, version-dispatched view of one account history.
	///
	/// Every arm validates exactly one stored representation through the same
	/// `PinaPod` reader the migration planner uses and borrows it immutably, so
	/// the view can never migrate, resize, or require a writable account.
	fn versioned_view_implementation(
		&self,
		crate_path: &syn::Path,
		struct_name: &syn::Ident,
		visibility: &syn::Visibility,
	) -> proc_macro2::TokenStream {
		let versions = &self.history.versions;
		let current = self.current_version;
		let version_type = self.version_type_tokens();
		let enum_name = versioned_enum_name(struct_name);
		let current_layout = versions
			.last()
			.map(|version| version.schema.layout)
			.expect("validated migration history has a current version");
		let error = quote!(#crate_path::ProgramError::InvalidAccountData);

		let mut variants = Vec::with_capacity(versions.len());
		let mut arms = Vec::with_capacity(versions.len());
		let mut version_arms = Vec::with_capacity(versions.len());

		for (number, version) in versions
			.iter()
			.take(versions.len().saturating_sub(1))
			.enumerate()
		{
			let number = number as u32;
			let variant = versioned_variant_name(number);
			let historical = historical_struct_name(struct_name, number);
			let (view, read) = match version.schema.layout {
				LayoutKind::Fixed => {
					let view = format_ident!("{}Zc", historical);
					(
						quote!(&'data #view),
						quote! {
							<#historical as #crate_path::PinaPodFixed>::read_exact(data)
								.map_err(|_| #error)?
						},
					)
				}
				LayoutKind::Compact => {
					let view = format_ident!("{}Ref", historical);
					(
						quote!(#view<'data>),
						quote! {
							#view::new(data).map_err(|_| #error)?
						},
					)
				}
			};
			let documentation = format!(
				"Account bytes stored at version {number}. Reading this variant does not migrate \
				 them."
			);
			variants.push(quote! {
				#[doc = #documentation]
				#variant(#view),
			});
			arms.push(quote! {
				#number => Ok(#enum_name::#variant(#read)),
			});
			version_arms.push(quote! {
				Self::#variant(_) => #number as #version_type,
			});
		}

		let current_view = match current_layout {
			LayoutKind::Fixed => {
				let view = format_ident!("{}Zc", struct_name);
				quote!(&'data #view)
			}
			LayoutKind::Compact => {
				let view = format_ident!("{}Ref", struct_name);
				quote!(#view<'data>)
			}
		};
		variants.push(quote! {
			/// Account bytes that already use the current representation.
			Current(#current_view),
		});
		arms.push(quote! {
			#current => Ok(#enum_name::Current(Self::try_from_bytes(data)?)),
		});
		version_arms.push(quote! {
			Self::Current(_) => <#struct_name as #crate_path::HasMigrationVersion>::CURRENT_VERSION,
		});

		let allow_large_stack = crate::support::host_allow_large_stack_frames();

		quote! {
			/// A read-only view of stored account bytes, dispatched by the version envelope.
			///
			/// The view validates one exact generated representation and borrows the bytes
			/// immutably: it never rewrites, resizes, or clears the account, and it never
			/// requires a writable borrow.
			///
			/// Prefer this only for read-mostly accounts whose one-time writable touch is
			/// genuinely hard to schedule. A caller that reads historical layouts must
			/// handle every representation this enum exposes, which is the branching the
			/// migration system exists to remove; prefer migrating the account whenever a
			/// writable touch is schedulable.
			#[allow(dead_code)]
			#visibility enum #enum_name<'data> {
				#(#variants)*
			}

			impl #enum_name<'_> {
				/// Return the stored version whose representation this view borrows.
				#[must_use]
				pub fn version(&self) -> <#struct_name as #crate_path::HasMigrationVersion>::Version {
					match self {
						#(#version_arms)*
					}
				}
			}

			#allow_large_stack
			impl #struct_name {
				/// Check account ownership and read its stored version without migrating.
				///
				/// The immutable runtime borrow is held for the complete callback, and the
				/// versioned view cannot escape it. Read-only accounts are supported. Pass
				/// the trusted program ID that owns the account; validate any required
				/// address, PDA, or authority relationship separately.
				///
				/// # Errors
				///
				/// Returns `InvalidAccountOwner` before borrowing a foreign-owned account,
				/// or propagates a borrow conflict, versioned decoding error, or callback
				/// error.
				pub fn with_versioned_account<R>(
					account: &#crate_path::AccountView,
					program_id: &#crate_path::Address,
					use_account: impl FnOnce(#enum_name<'_>) -> Result<R, #crate_path::ProgramError>,
				) -> Result<R, #crate_path::ProgramError> {
					<&#crate_path::AccountView as #crate_path::AccountInfoValidation>::assert_owner(
						account,
						program_id,
					)?;
					let data = account.try_borrow()?;
					let view = Self::try_from_bytes_versioned(&data)?;

					use_account(view)
				}

				/// Validate and borrow stored bytes at the version their envelope names.
				///
				/// This accessor never mutates, resizes, or requires a writable borrow, so it
				/// reads a stale account the current transaction cannot write. Unknown
				/// versions, future versions, foreign discriminators, and malformed
				/// representations all fail closed.
				///
				/// This byte decoder cannot validate runtime ownership or account identity.
				/// Before borrowing bytes from an `AccountView`, assert its expected owner
				/// and any required address or PDA. A discriminator does not authenticate
				/// the source. Prefer `Self::with_versioned_account` for on-chain reads.
				///
				/// # Errors
				///
				/// Returns `DataTooShort` when the bytes end inside the version envelope,
				/// `InvalidAccountData` when the discriminator is foreign or the bytes are not
				/// one exact representation of the stored version, and
				/// `InvalidMigrationVersion` when the stored version is unknown to this program
				/// or newer than its current schema.
				pub fn try_from_bytes_versioned(
					data: &[u8],
				) -> Result<#enum_name<'_>, #crate_path::ProgramError> {
					if !<Self as #crate_path::HasDiscriminator>::matches_discriminator(data) {
						return Err(#error);
					}
					let stored =
						<Self as #crate_path::HasMigrationVersion>::read_migration_version(data)?;
					let stored = <<Self as #crate_path::HasMigrationVersion>::Version as #crate_path::MigrationVersion>::into_u32(stored);

					match stored {
						#(#arms)*
						_ => Err(#crate_path::PinaProgramError::InvalidMigrationVersion.into()),
					}
				}
			}
		}
	}

	/// Generate one adjacent, allocator-free migration step at a time when any
	/// historical representation is compact. The executor repeats this contract
	/// atomically until it reaches the current version.
	fn variable_account_implementation(
		&self,
		crate_path: &syn::Path,
		struct_name: &syn::Ident,
		visibility: &syn::Visibility,
	) -> syn::Result<proc_macro2::TokenStream> {
		let versions = &self.history.versions;
		let current = self.current_version;
		let disc_bytes = usize::from(self.discriminator_bytes);
		let header_size = disc_bytes + self.version_bytes();
		let module_name = format_ident!(
			"__pina_{}_account_migrations",
			struct_name.to_string().to_snake_case(),
		);
		let transition_modules: Vec<_> = versions
			.iter()
			.enumerate()
			.skip(1)
			.filter_map(|(to, version)| {
				let transition = version
					.transition
					.as_ref()
					.expect("validated account history has adjacent transitions");
				if transition.mode != TransitionMode::Manual {
					return None;
				}
				let from = to - 1;
				let name = format_ident!("v{}_to_v{}", from, to);
				let (from_u32, to_u32) = (from as u32, to as u32);
				let relative = pina_abi::transition_path(&self.history.identity, from_u32, to_u32)
					.to_string_lossy()
					.replace('\\', "/");
				let include_path = format!("/{}{}", self.manifest_prefix, relative);
				let typed =
					uses_typed_manual(&versions[from].schema, header_size, &self.defined_types);
				let aliases = typed.then(|| {
					manual_transition_type_aliases(
						crate_path,
						struct_name,
						from_u32,
						to_u32,
						current,
						versions[from].schema.layout,
						version.schema.layout,
					)
				});

				Some(quote! {
					pub(crate) mod #name {
						#aliases
						include!(concat!(env!("CARGO_MANIFEST_DIR"), #include_path));
					}
				})
			})
			.collect();
		let transition_mod_block = (!transition_modules.is_empty()).then(|| {
			quote! {
				#[allow(dead_code, clippy::trivially_copy_pass_by_ref)]
				mod #module_name {
					#(#transition_modules)*
				}
			}
		});
		let historical_structs = versions
			.iter()
			.enumerate()
			.take(versions.len().saturating_sub(1))
			.map(|(number, version)| {
				historical_struct(
					crate_path,
					struct_name,
					version,
					number as u32,
					self.discriminator_bytes,
					self.version_bytes(),
					&self.defined_types,
					visibility,
				)
			})
			.collect::<syn::Result<Vec<_>>>()?;

		let dest_buf_ident = format_ident!("destination");
		let mut planner_arms = Vec::with_capacity(versions.len().saturating_sub(1));
		let mut apply_arms = Vec::with_capacity(versions.len().saturating_sub(1));
		for (index, source) in versions
			.iter()
			.take(versions.len().saturating_sub(1))
			.enumerate()
		{
			let destination = &versions[index + 1];
			let transition = destination
				.transition
				.as_ref()
				.expect("validated account history has adjacent transitions");
			let from = index as u32;
			let to = from + 1;
			let source_type = historical_struct_name(struct_name, from);
			let destination_type = (to != current).then(|| historical_struct_name(struct_name, to));
			let dest_ident = destination_type
				.clone()
				.unwrap_or_else(|| struct_name.clone());
			let transition_name = format_ident!("v{from}_to_v{to}");
			let typed_manual = transition.mode == TransitionMode::Manual
				&& uses_typed_manual(&source.schema, header_size, &self.defined_types);

			let source_fixed_size = source
				.schema
				.fixed_payload_size_with_defined(&self.defined_types)
				.and_then(|size| header_size.checked_add(size));
			let dest_fixed_size = destination
				.schema
				.fixed_payload_size_with_defined(&self.defined_types)
				.and_then(|size| header_size.checked_add(size));
			let source_max_size = checked_total_size(
				source_max_size(&source.schema, header_size, &self.defined_types),
				struct_name,
				"historical migration size overflowed",
			)?;

			let (validate_and_size, apply_body) = if typed_manual {
				match (source.schema.layout, destination.schema.layout) {
					(LayoutKind::Fixed, LayoutKind::Fixed) => {
						let src_size = checked_total_size(
							source_fixed_size,
							struct_name,
							"fixed source size overflowed",
						)?;
						let dst_size = checked_total_size(
							dest_fixed_size,
							struct_name,
							"fixed destination size overflowed",
						)?;
						let work_size = src_size.max(dst_size);
						(
							quote! {
								<#source_type as #crate_path::PinaPodFixed>::read_exact(data)
									.map_err(|_| #crate_path::ProgramError::InvalidAccountData)?;
								let target_size = #dst_size;
								let working_size = #work_size;
							},
							quote! {
								let mut __pina_src = [0_u8; #src_size];
								let Some(__pina_src_slice) = destination.get(..#src_size) else {
									return;
								};
								__pina_src.copy_from_slice(__pina_src_slice);
								let Ok(__pina_from) = <#source_type as #crate_path::PinaPodFixed>::read_exact(&__pina_src) else {
									return;
								};
								let __pina_disc = __pina_from.discriminator;
								let Some(__pina_dst) = destination.get_mut(..#dst_size) else {
									return;
								};
								let _ = <#dest_ident as #crate_path::PinaPodFixed>::initialize(__pina_dst, |__pina_to| {
									__pina_to.discriminator = __pina_disc;
									#module_name::#transition_name::migrate(__pina_from, __pina_to);
									::core::result::Result::Ok(())
								});
							},
						)
					}
					(LayoutKind::Fixed, LayoutKind::Compact) => {
						let src_size = checked_total_size(
							source_fixed_size,
							struct_name,
							"fixed source size overflowed",
						)?;
						(
							quote! {
								let __pina_from = <#source_type as #crate_path::PinaPodFixed>::read_exact(data)
									.map_err(|_| #crate_path::ProgramError::InvalidAccountData)?;
								let target_size = #module_name::#transition_name::target_size(__pina_from)
									.ok_or(#crate_path::PinaProgramError::MigrationUnavailable)?;
								let working_size = data.len().max(target_size);
							},
							quote! {
								let mut __pina_src = [0_u8; #src_size];
								let Some(__pina_src_slice) = destination.get(..#src_size) else {
									return;
								};
								__pina_src.copy_from_slice(__pina_src_slice);
								let Ok(__pina_from) = <#source_type as #crate_path::PinaPodFixed>::read_exact(&__pina_src) else {
									return;
								};
								let __pina_disc = __pina_from.discriminator;
								let Some(__pina_dst) = destination.get_mut(..target_size) else {
									return;
								};
								let mut __pina_writer = #crate_path::CompactMigrationWriter::<#dest_ident>::new(
									__pina_dst,
									&__pina_disc,
								);
								#module_name::#transition_name::migrate(__pina_from, &mut __pina_writer);
							},
						)
					}
					(LayoutKind::Compact, LayoutKind::Fixed) => {
						let source_ref = format_ident!("{}Ref", source_type);
						let dst_size = checked_total_size(
							dest_fixed_size,
							struct_name,
							"fixed destination size overflowed",
						)?;
						(
							quote! {
								let _ = #source_ref::new(data)
									.map_err(|_| #crate_path::ProgramError::InvalidAccountData)?;
								let target_size = #dst_size;
								let working_size = data.len().max(target_size);
							},
							quote! {
								let mut __pina_src = [0_u8; #source_max_size];
								let (Some(__pina_src_slice), Some(__pina_src_buf)) =
									(destination.get(..source_len), __pina_src.get_mut(..source_len))
								else {
									return;
								};
								__pina_src_buf.copy_from_slice(__pina_src_slice);
								let mut __pina_disc = [0_u8; #disc_bytes];
								let Some(__pina_disc_slice) = __pina_src.get(..#disc_bytes) else {
									return;
								};
								__pina_disc.copy_from_slice(__pina_disc_slice);
								let Ok(__pina_from) = #source_ref::new(&__pina_src[..source_len]) else {
									return;
								};
								let Some(__pina_dst) = destination.get_mut(..#dst_size) else {
									return;
								};
								let _ = <#dest_ident as #crate_path::PinaPodFixed>::initialize(__pina_dst, |__pina_to| {
									__pina_to.discriminator = __pina_disc;
									#module_name::#transition_name::migrate(&__pina_from, __pina_to);
									::core::result::Result::Ok(())
								});
							},
						)
					}
					(LayoutKind::Compact, LayoutKind::Compact) => {
						let source_ref = format_ident!("{}Ref", source_type);
						(
							quote! {
								let __pina_from = #source_ref::new(data)
									.map_err(|_| #crate_path::ProgramError::InvalidAccountData)?;
								let target_size = #module_name::#transition_name::target_size(&__pina_from)
									.ok_or(#crate_path::PinaProgramError::MigrationUnavailable)?;
								let working_size = data.len().max(target_size);
							},
							quote! {
								let mut __pina_src = [0_u8; #source_max_size];
								let (Some(__pina_src_slice), Some(__pina_src_buf)) =
									(destination.get(..source_len), __pina_src.get_mut(..source_len))
								else {
									return;
								};
								__pina_src_buf.copy_from_slice(__pina_src_slice);
								let mut __pina_disc = [0_u8; #disc_bytes];
								let Some(__pina_disc_slice) = __pina_src.get(..#disc_bytes) else {
									return;
								};
								__pina_disc.copy_from_slice(__pina_disc_slice);
								let Ok(__pina_from) = #source_ref::new(&__pina_src[..source_len]) else {
									return;
								};
								let Some(__pina_dst) = destination.get_mut(..target_size) else {
									return;
								};
								let mut __pina_writer = #crate_path::CompactMigrationWriter::<#dest_ident>::new(
									__pina_dst,
									&__pina_disc,
								);
								#module_name::#transition_name::migrate(&__pina_from, &mut __pina_writer);
							},
						)
					}
				}
			} else if transition.mode == TransitionMode::Automatic {
				let src_size = checked_total_size(
					source_fixed_size,
					struct_name,
					"fixed source size overflowed",
				)?;
				let dst_size = checked_total_size(
					dest_fixed_size,
					struct_name,
					"fixed destination size overflowed",
				)?;
				let work_size = src_size.max(dst_size);
				let collapsed =
					pina_abi::collapse_automatic_chain(versions, from, to, &self.defined_types)
						.ok_or_else(|| {
							syn::Error::new_spanned(
								struct_name,
								format!(
									"could not synthesize automatic transition v{from} -> v{to}"
								),
							)
						})?;
				let body = emit_move_plan_tokens(&collapsed.plan, header_size, &dest_buf_ident);
				(
					quote! {
						<#source_type as #crate_path::PinaPodFixed>::read_exact(data)
							.map_err(|_| #crate_path::ProgramError::InvalidAccountData)?;
						let target_size = #dst_size;
						let working_size = #work_size;
					},
					body,
				)
			} else {
				let validate_source = match source.schema.layout {
					LayoutKind::Fixed => {
						quote! {
							<#source_type as #crate_path::PinaPodFixed>::read_exact(data)
								.map_err(|_| #crate_path::ProgramError::InvalidAccountData)?;
						}
					}
					LayoutKind::Compact => {
						quote! {
							<#source_type as #crate_path::PinaPodCompact>::validate(data)
								.map_err(|_| #crate_path::ProgramError::InvalidAccountData)?;
						}
					}
				};
				let dynamic = source.schema.layout == LayoutKind::Compact
					|| destination.schema.layout == LayoutKind::Compact;
				let sizes = if dynamic {
					quote! {
						let target_size = #module_name::#transition_name::target_size(data)
							.ok_or(#crate_path::PinaProgramError::MigrationUnavailable)?;
						let working_size = #module_name::#transition_name::working_size(
							data,
							target_size,
						)
						.ok_or(#crate_path::PinaProgramError::MigrationUnavailable)?;
					}
				} else {
					let src_size = checked_total_size(
						source_fixed_size,
						struct_name,
						"fixed source size overflowed",
					)?;
					let dst_size = checked_total_size(
						dest_fixed_size,
						struct_name,
						"fixed destination size overflowed",
					)?;
					let work_size = src_size.max(dst_size);
					quote! {
						let target_size = #dst_size;
						let working_size = #work_size;
					}
				};
				(
					quote! {
						#validate_source
						#sizes
					},
					quote! {
						#module_name::#transition_name::migrate(destination);
					},
				)
			};

			let validate_size = match (&destination.schema.layout, destination_type) {
				(LayoutKind::Fixed, None) => {
					quote! {
						if target_size
							!= ::core::mem::size_of::<<#struct_name as #crate_path::PinaPodFixed>::Zc>()
						{
							return Err(#crate_path::ProgramError::InvalidAccountData);
						}
					}
				}
				(LayoutKind::Fixed, Some(destination_type)) => {
					quote! {
						if target_size
							!= ::core::mem::size_of::<<#destination_type as #crate_path::PinaPodFixed>::Zc>()
						{
							return Err(#crate_path::ProgramError::InvalidAccountData);
						}
					}
				}
				(LayoutKind::Compact, None) => {
					quote! {
						<#struct_name as #crate_path::PinaPodCompact>::validate_storage_len(target_size)
							.map_err(|_| #crate_path::ProgramError::InvalidAccountData)?;
					}
				}
				(LayoutKind::Compact, Some(destination_type)) => {
					quote! {
						<#destination_type as #crate_path::PinaPodCompact>::validate_storage_len(target_size)
							.map_err(|_| #crate_path::ProgramError::InvalidAccountData)?;
					}
				}
			};
			planner_arms.push(quote! {
				#from => {
					#validate_and_size
					#validate_size
					#crate_path::AccountMigrationPlan::try_with_working_size(
						#from,
						#to,
						target_size,
						working_size,
						1,
						(#from, data.len(), target_size),
					)
				}
			});
			apply_arms.push(quote! {
				#from => {
					#apply_body
				}
			});
		}

		let mut destination_validation_arms = Vec::with_capacity(versions.len().saturating_sub(1));
		for (number, version) in versions.iter().enumerate().skip(1) {
			let number = number as u32;
			let validation = if number == current {
				match version.schema.layout {
					LayoutKind::Fixed => {
						// Destination validation runs before the version marker
						// is committed, so validate structurally without the
						// migration envelope check that the generic account
						// validation path enforces.
						#[cfg(feature = "validation")]
						{
							quote! {
								if data.len() != ::core::mem::size_of::<
									<Self as #crate_path::PinaPodFixed>::Zc,
								>() {
									return Err(#crate_path::ProgramError::InvalidAccountData);
								}
								let value = <Self as #crate_path::PinaPodFixed>::read_exact(data)
									.map_err(|_| #crate_path::ProgramError::InvalidAccountData)?;
								<Self as #crate_path::PinaAccount>::validate_account_value(value)
							}
						}
						#[cfg(not(feature = "validation"))]
						{
							quote! {
								<Self as #crate_path::PinaPodFixed>::validate_exact(data)
									.map_err(|_| #crate_path::ProgramError::InvalidAccountData)
							}
						}
					}
					LayoutKind::Compact => {
						quote! {
							<Self as #crate_path::PinaPodCompact>::validate(data)
								.map_err(|_| #crate_path::ProgramError::InvalidAccountData)
						}
					}
				}
			} else {
				let historical = historical_struct_name(struct_name, number);
				match version.schema.layout {
					LayoutKind::Fixed => {
						quote! {
							<#historical as #crate_path::PinaPodFixed>::validate_exact(data)
								.map_err(|_| #crate_path::ProgramError::InvalidAccountData)
						}
					}
					LayoutKind::Compact => {
						quote! {
							<#historical as #crate_path::PinaPodCompact>::validate(data)
								.map_err(|_| #crate_path::ProgramError::InvalidAccountData)
						}
					}
				}
			};
			destination_validation_arms.push(quote! {
				#number => #validation,
			});
		}
		let validate_current = (versions
			.last()
			.is_some_and(|version| version.schema.layout == LayoutKind::Compact))
		.then(|| {
			quote! {
				fn validate_current_migration(data: &[u8]) -> #crate_path::ProgramResult {
					<Self as #crate_path::HasMigrationVersion>::require_current_migration_version(data)?;
					<Self as #crate_path::PinaCompactAccount>::validate_account_data(data)
				}
			}
		});
		let max_inline = current.min(u32::from(MAX_INLINE_STEPS)) as u16;
		let allow_large_stack = crate::support::host_allow_large_stack_frames();

		Ok(quote! {
			#transition_mod_block

			#(#historical_structs)*

			#allow_large_stack
			impl #crate_path::MigratableAccount for #struct_name {
				type Plan = (u32, usize, usize);

				const MAX_INLINE_STEPS: u16 = #max_inline;

				fn plan_migration(
					data: &[u8],
				) -> Result<#crate_path::AccountMigrationPlan<Self::Plan>, #crate_path::ProgramError> {
					if !<Self as #crate_path::HasDiscriminator>::matches_discriminator(data) {
						return Err(#crate_path::ProgramError::InvalidAccountData);
					}
					let stored = <Self as #crate_path::HasMigrationVersion>::read_migration_version(data)?;
					let stored = <<Self as #crate_path::HasMigrationVersion>::Version as #crate_path::MigrationVersion>::into_u32(stored);
					match stored {
						#(#planner_arms)*
						_ => Err(#crate_path::PinaProgramError::InvalidMigrationVersion.into()),
					}
				}

				fn apply_migration(plan: Self::Plan, destination: &mut [u8]) {
					let (step, source_len, target_size) = plan;
					let _ = (&destination, source_len, target_size);
					match step {
						#(#apply_arms)*
						_ => {}
					}
				}

				fn validate_migration_destination(
					version: u32,
					data: &[u8],
				) -> #crate_path::ProgramResult {
					if !<Self as #crate_path::HasDiscriminator>::matches_discriminator(data) {
						return Err(#crate_path::ProgramError::InvalidAccountData);
					}
					match version {
						#(#destination_validation_arms)*
						_ => Err(#crate_path::PinaProgramError::InvalidMigrationVersion.into()),
					}
				}

				#validate_current
			}
		})
	}
}

const MAX_INLINE_STEPS: u16 = 8;

/// Render the Rust integer type for one program-wide version encoding.
pub(crate) fn version_type_tokens(version_type: MigrationVersionType) -> proc_macro2::TokenStream {
	match version_type {
		MigrationVersionType::U8 => quote!(u8),
		MigrationVersionType::U16 => quote!(u16),
		MigrationVersionType::U32 => quote!(u32),
	}
}

/// The instruction-space envelope gate for one `#[discriminator]` enum.
///
/// Derived from the checked-in manifest: every recorded instruction contract
/// pins its discriminant value to the newest version the program knows, so
/// instruction dispatch cannot accept a version byte the deployed program
/// never emitted. Zero-field instructions are the motivation — their programs
/// have no payload to parse, so without this gate no byte in the version slot
/// would ever be checked on the wire.
pub(crate) struct InstructionEnvelopeGate {
	/// `discriminant value → newest recorded version`, sorted by value.
	///
	/// Only instructions whose recorded schema has zero user fields are
	/// listed: a payload instruction's own parse already validates the version
	/// through its generated `try_from_bytes`, so gating it again would tax
	/// every dispatch for no added safety.
	versions: Vec<(u64, u32)>,
	version_type: MigrationVersionType,
}

impl InstructionEnvelopeGate {
	/// Emit an envelope-checking `IntoDiscriminator` implementation.
	///
	/// The generated parse keeps every error the discriminator check produces,
	/// reports a missing version byte as `InvalidInstructionData` (the same
	/// wrong-width error the payload path returns), and reports an unknown or
	/// future version as `InvalidMigrationVersion` (the same typed error the
	/// payload path returns). Known stale versions still parse: migration-aware
	/// dispatch receives them and normalizes.
	pub(crate) fn implementation(
		&self,
		crate_path: &syn::Path,
		enum_name: &syn::Ident,
		primitive: &impl quote::ToTokens,
	) -> proc_macro2::TokenStream {
		let version_type = version_type_tokens(self.version_type);
		let version_bytes = self.version_type.bytes();
		let header_end = quote!(
			(::core::mem::size_of::<#primitive>() + #version_bytes)
		);
		let arms = self.versions.iter().map(|(value, current)| {
			// Unsuffixed so the arm infers the enum's primitive width: the
			// manifest stores discriminators as `u64` regardless of encoding.
			let value = proc_macro2::Literal::u64_unsuffixed(*value);
			quote! {
				#value => ::core::option::Option::Some(#current as #version_type),
			}
		});

		quote! {
			const _: () = assert!(
				::core::mem::size_of::<#enum_name>() == ::core::mem::size_of::<#primitive>(),
				concat!(
					"The size of the enum `",
					stringify!(#enum_name),
					"` must match the size of its primitive representation
					`",
					stringify!(#primitive),
					"`."
				),
			);

			impl #crate_path::IntoDiscriminator for #enum_name {
				#[inline]
				fn discriminator_from_bytes(
					bytes: &[u8],
				) -> ::core::result::Result<Self, #crate_path::ProgramError> {
					// One parse feeds both the envelope gate and the final
					// conversion: the gate must not pay a second decode on the
					// dispatch hot path.
					let value =
						<#primitive as #crate_path::IntoDiscriminator>::discriminator_from_bytes(
							bytes,
						)?;
					if let ::core::option::Option::Some(current) =
						Self::__pina_instruction_envelope_current(value)
					{
						let encoded = bytes
							.get(::core::mem::size_of::<#primitive>()..#header_end)
							.ok_or(#crate_path::ProgramError::InvalidInstructionData)?;
						let mut stored = [0_u8; #version_bytes];
						stored.copy_from_slice(encoded);
						let stored = #version_type::from_le_bytes(stored);
						if stored > current {
							return Err(#crate_path::PinaProgramError::InvalidMigrationVersion
								.into());
						}
						if stored == current && bytes.len() != #header_end {
							return Err(#crate_path::ProgramError::InvalidInstructionData);
						}
					}
					Self::try_from(value)
				}

				fn write_discriminator(&self, bytes: &mut [u8]) {
					(*self as #primitive).write_discriminator(bytes);
				}

				fn try_write_discriminator(
					&self,
					bytes: &mut [u8],
				) -> ::core::result::Result<(), #crate_path::ProgramError> {
					(*self as #primitive).try_write_discriminator(bytes)
				}

				fn matches_discriminator(&self, bytes: &[u8]) -> bool {
					(*self as #primitive).matches_discriminator(bytes)
				}
			}

			impl #enum_name {
				/// Newest recorded version per enveloped instruction
				/// discriminant, or `None` when the discriminant names an
				/// unenveloped instruction space.
				#[doc(hidden)]
				const fn __pina_instruction_envelope_current(
					value: #primitive,
				) -> ::core::option::Option<#version_type> {
					match value {
						#(#arms)*
						_ => ::core::option::Option::None,
					}
				}
			}
		}
	}
}

/// Resolve the instruction-space envelope gate for a `#[discriminator]` enum.
///
/// Returns `None` when the expanding crate has no migration manifest or the
/// manifest records no instruction contracts: programs that never opted into
/// envelopes keep the plain discriminator parser and its exact expansion.
pub(crate) fn instruction_envelope_gate(
	enum_name: &syn::Ident,
) -> syn::Result<Option<InstructionEnvelopeGate>> {
	let Some((program_dir, _prefix)) = discover_program_dir() else {
		return Ok(None);
	};
	instruction_envelope_gate_at(enum_name, &program_dir.join(MANIFEST_PATH))
}

/// Pure variant for tests: resolve the gate from the manifest at `path`.
fn instruction_envelope_gate_at(
	enum_name: &syn::Ident,
	path: &std::path::Path,
) -> syn::Result<Option<InstructionEnvelopeGate>> {
	let Some(manifest) = read_validated_manifest(enum_name, path)? else {
		return Ok(None);
	};

	let mut versions = manifest
		.contracts
		.values()
		.filter(|history| history.identity.kind == ContractKind::Instruction && history.envelope)
		.filter(|history| {
			// Zero-field instructions are the fail-open case: with no payload
			// to parse, nothing else ever reads the version byte.
			history
				.versions
				.last()
				.is_some_and(|version| version.schema.fields.is_empty())
		})
		.map(|history| {
			let value = history.identity.discriminator_value().map_err(|error| {
				syn::Error::new_spanned(
					enum_name,
					format!("invalid migration manifest discriminator: {error}"),
				)
			})?;
			// `manifest.validate()` bounds every version number by the
			// encoding's maximum, so the subtraction cannot underflow and the
			// stored current version always fits the encoding.
			let current = history.versions.len().saturating_sub(1) as u32;

			Ok((value, current))
		})
		.collect::<syn::Result<Vec<_>>>()?;
	versions.sort_unstable();
	versions.dedup();

	if versions.is_empty() {
		return Ok(None);
	}

	Ok(Some(InstructionEnvelopeGate {
		versions,
		version_type: manifest.version_type,
	}))
}

/// How a schema declaration takes part in the checked-in ABI history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Coverage {
	/// Not recorded: no envelope and no snapshot.
	None,
	/// Recorded without an envelope: the build only proves the payload still
	/// matches its snapshot. Only instructions under an auto policy.
	Snapshot,
	/// Recorded with a version envelope and its generated history.
	Envelope,
}

/// Resolve how one schema declaration takes part in ABI history.
///
/// The checked-in manifest is the only policy source: an explicit per-item
/// `migrations = false` wins over the recorded auto policy, and a missing
/// manifest means no auto policy exists yet. An auto policy envelopes accounts
/// and events, but records an instruction without an envelope unless it opts
/// in with the `migrations` token. A `migrations = false` on a contract the
/// manifest records with an envelope is rejected because stripping an
/// envelope is itself a wire-format change.
pub(crate) fn resolve_opt_in(
	item: &ItemStruct,
	kind: ContractKind,
	declared: Option<bool>,
	manifest: Option<&MigrationManifest>,
) -> syn::Result<Coverage> {
	let records_envelope = || {
		manifest.is_some_and(|manifest| {
			manifest
				.contract_for_source(kind, &item.ident.to_string())
				.is_ok_and(|history| history.envelope)
		})
	};
	match declared {
		Some(false) => {
			if records_envelope() {
				return Err(syn::Error::new_spanned(
					item,
					format!(
						"`migrations = false` on `{}` would remove an envelope the migration \
						 manifest already records; removing an envelope is a wire-format change \
						 that `pina migrations create` must record deliberately. Keep the \
						 contract migration-aware or retire its history first",
						item.ident
					),
				));
			}
			Ok(Coverage::None)
		}
		None if !manifest.is_some_and(|manifest| manifest.auto.contains(kind)) => {
			// Neither a token nor the recorded policy covers the declaration,
			// so expanding it bare would silently drop an envelope the manifest
			// records, for instance after a hand edit of its `auto` policy.
			if records_envelope() {
				return Err(syn::Error::new_spanned(
					item,
					format!(
						"`{}` has no `migrations` token and the recorded auto policy does not \
						 cover it, but the migration manifest records it with a version \
						 envelope; removing an envelope is a wire-format change that `pina \
						 migrations create` must record deliberately. Restore the `migrations` \
						 token or the policy that covered it",
						item.ident
					),
				));
			}
			Ok(Coverage::None)
		}
		None if kind == ContractKind::Instruction => Ok(Coverage::Snapshot),
		// An explicit `migrations` token, or an auto policy covering an account
		// or event, keeps the version envelope.
		Some(true) | None => Ok(Coverage::Envelope),
	}
}

struct CachedManifest {
	len: u64,
	modified: Option<SystemTime>,
	manifest: Arc<MigrationManifest>,
}

enum ManifestLoadError {
	Io(std::io::Error),
	Decode(String),
}

/// Read, decode, and validate `path`, caching the parsed manifest by
/// `(len, modified)` so repeated macro invocations within one compilation avoid
/// re-parsing and re-validating `migrations/manifest.json`.
fn load_cached_manifest(
	path: &std::path::Path,
) -> Result<Option<Arc<MigrationManifest>>, ManifestLoadError> {
	static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedManifest>>> = OnceLock::new();
	let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
	let metadata = match std::fs::metadata(path) {
		Ok(meta) => meta,
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
			cache
				.lock()
				.unwrap_or_else(std::sync::PoisonError::into_inner)
				.remove(path);
			return Ok(None);
		}
		Err(error) => return Err(ManifestLoadError::Io(error)),
	};
	let len = metadata.len();
	let modified = metadata.modified().ok();
	{
		let guard = cache
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		if let Some(cached) = guard.get(path)
			&& cached.len == len
			&& cached.modified.is_some()
			&& cached.modified == modified
		{
			return Ok(Some(Arc::clone(&cached.manifest)));
		}
	}
	let source = std::fs::read(path).map_err(ManifestLoadError::Io)?;
	let manifest = Arc::new(pina_abi::decode_manifest(&source).map_err(ManifestLoadError::Decode)?);
	cache
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner)
		.insert(
			path.to_path_buf(),
			CachedManifest {
				len,
				modified,
				manifest: Arc::clone(&manifest),
			},
		);
	Ok(Some(manifest))
}

/// Read and validate the checked-in manifest for a schema declaration.
///
/// The manifest is read for every schema declaration because the recorded
/// auto policy decides whether an unannotated declaration opts in. Returns
/// `None` in place of the manifest when the program has no manifest yet. The
/// program directory is always returned so callers can name the expected path
/// in diagnostics.
pub(crate) fn read_manifest(
	item: &ItemStruct,
) -> syn::Result<(Option<Arc<MigrationManifest>>, PathBuf, String)> {
	let Some((program_dir, prefix)) = discover_program_dir() else {
		return Ok((
			None,
			PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default()),
			String::new(),
		));
	};
	let manifest = read_manifest_at(item, &program_dir)?;
	Ok((manifest, program_dir, prefix))
}

/// Locate the program directory that owns `migrations/manifest.json`.
///
/// Starts at `CARGO_MANIFEST_DIR` and walks up. A crate that source-includes a
/// program (`#[path = "../../src/lib.rs"]`, as Surfpool harnesses do) expands
/// the program's macros with the harness's manifest directory, so a direct
/// lookup would miss the manifest and silently compile the program
/// unenveloped. Returns the discovered directory and the `../` prefix that
/// resolves generated file paths from the expanding crate.
#[cfg(test)]
std::thread_local! {
	static TEST_MANIFEST_DIR: std::cell::RefCell<Option<PathBuf>> =
		const { std::cell::RefCell::new(None) };
}

pub(crate) fn discover_program_dir() -> Option<(PathBuf, String)> {
	#[cfg(test)]
	let start = TEST_MANIFEST_DIR.with(|override_dir| {
		override_dir
			.borrow()
			.clone()
			.or_else(|| std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from))
	})?;
	#[cfg(not(test))]
	let start = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR")?);
	let mut current = start.clone();
	let mut prefix = String::new();
	loop {
		if current.join(MANIFEST_PATH).is_file() {
			return Some((current, prefix));
		}
		if !current.pop() {
			return None;
		}
		prefix.push_str("../");
	}
}

/// Read and validate `migrations/manifest.json` under `program_dir`.
fn read_manifest_at(
	item: &ItemStruct,
	program_dir: &std::path::Path,
) -> syn::Result<Option<Arc<MigrationManifest>>> {
	let path = program_dir.join(MANIFEST_PATH);
	load_cached_manifest(&path).map_err(|error| {
		match error {
			ManifestLoadError::Io(error) => {
				// This fires before the opt-in is resolved, so the message must
				// not claim that the declaration opted into anything.
				syn::Error::new_spanned(
					item,
					format!(
						"`{}` cannot resolve its migration policy because {} could not be read \
						 ({error}); repair the file, or delete it if the program should not opt \
						 into migrations (`pina migrations create` regenerates it)",
						item.ident,
						path.display()
					),
				)
			}
			ManifestLoadError::Decode(error) => {
				syn::Error::new_spanned(
					item,
					format!("invalid migration manifest {}: {error}", path.display()),
				)
			}
		}
	})
}

/// Resolve opt-in from the manifest policy and load the contract history for
/// account and event declarations.
pub(crate) fn expansion(
	item: &ItemStruct,
	kind: ContractKind,
	layout: LayoutKind,
	declared: Option<bool>,
) -> syn::Result<Option<MigrationExpansion>> {
	let (manifest, program_dir, manifest_prefix) = read_manifest(item)?;
	resolve_expansion(
		item,
		kind,
		layout,
		declared,
		manifest.as_deref(),
		&program_dir,
		&manifest_prefix,
	)
}

/// Resolve opt-in for an `#[instruction]` declaration, returning snapshot
/// metadata when the instruction is recorded without an envelope so `rustc`
/// tracks `migrations/manifest.json` and exposes `ABI_VERSION`/`SCHEMA_SHA256`.
pub(crate) fn instruction_expansion(
	item: &ItemStruct,
	layout: LayoutKind,
	declared: Option<bool>,
) -> syn::Result<InstructionMigration> {
	let (manifest, program_dir, manifest_prefix) = read_manifest(item)?;
	resolve_instruction_expansion(
		item,
		layout,
		declared,
		manifest.as_deref(),
		&program_dir,
		&manifest_prefix,
	)
}

/// [`instruction_expansion`] with the manifest already read, so every branch is
/// testable without a program directory on disk.
fn resolve_instruction_expansion(
	item: &ItemStruct,
	layout: LayoutKind,
	declared: Option<bool>,
	manifest: Option<&MigrationManifest>,
	program_dir: &std::path::Path,
	manifest_prefix: &str,
) -> syn::Result<InstructionMigration> {
	match resolve_opt_in(item, ContractKind::Instruction, declared, manifest)? {
		Coverage::None => Ok(InstructionMigration::None),
		Coverage::Snapshot => {
			let manifest = manifest.expect("an auto policy comes from a checked-in manifest");
			let snapshot = verify_snapshot(
				item,
				ContractKind::Instruction,
				layout,
				manifest,
				manifest_prefix,
			)?;
			Ok(InstructionMigration::Snapshot(snapshot))
		}
		Coverage::Envelope => {
			let manifest = require_manifest(item, manifest, program_dir)?;
			MigrationExpansion::load(
				item,
				ContractKind::Instruction,
				layout,
				manifest,
				program_dir,
				manifest_prefix,
			)
			.map(|expansion| InstructionMigration::Envelope(Box::new(expansion)))
		}
	}
}

/// [`expansion`] with the manifest already read, so every branch is testable
/// without a program directory on disk.
fn resolve_expansion(
	item: &ItemStruct,
	kind: ContractKind,
	layout: LayoutKind,
	declared: Option<bool>,
	manifest: Option<&MigrationManifest>,
	program_dir: &std::path::Path,
	manifest_prefix: &str,
) -> syn::Result<Option<MigrationExpansion>> {
	match resolve_opt_in(item, kind, declared, manifest)? {
		Coverage::None => Ok(None),
		Coverage::Snapshot => {
			// An auto policy is only ever read from a manifest, so one exists.
			let manifest = manifest.expect("an auto policy comes from a checked-in manifest");
			let _ = verify_snapshot(item, kind, layout, manifest, manifest_prefix)?;
			Ok(None)
		}
		Coverage::Envelope => {
			let manifest = require_manifest(item, manifest, program_dir)?;
			MigrationExpansion::load(item, kind, layout, manifest, program_dir, manifest_prefix)
				.map(Some)
		}
	}
}

/// Require a manifest for a declaration that opts into an envelope.
fn require_manifest<'a>(
	item: &ItemStruct,
	manifest: Option<&'a MigrationManifest>,
	program_dir: &std::path::Path,
) -> syn::Result<&'a MigrationManifest> {
	manifest.ok_or_else(|| {
		syn::Error::new_spanned(
			item,
			format!(
				"{} is opted into migrations, but {} does not exist; run `pina migrations create`",
				item.ident,
				program_dir.join(MANIFEST_PATH).display()
			),
		)
	})
}

/// Prove an unenveloped declaration still matches its recorded snapshot.
///
/// Nothing on the wire names a version for it, so a changed payload would be
/// misread by every existing client. The build fails until `pina migrations
/// create` records the change, which it only does while nothing is published.
fn verify_snapshot(
	item: &ItemStruct,
	kind: ContractKind,
	layout: LayoutKind,
	manifest: &MigrationManifest,
	manifest_prefix: &str,
) -> syn::Result<SnapshotExpansion> {
	let history = manifest
		.contract_for_source(kind, &item.ident.to_string())
		.map_err(|error| syn::Error::new_spanned(item, error))?;
	if history.envelope {
		return Err(syn::Error::new_spanned(
			item,
			format!(
				"the migration manifest records `{}` with a version envelope, but it no longer \
				 opts in with the `migrations` token; removing an envelope is a wire-format change \
				 that `pina migrations create` must record deliberately",
				item.ident
			),
		));
	}
	let current = history
		.current()
		.expect("a validated migration history has a current version");
	let source_schema = pina_abi::data_schema_with_defined(item, layout, &manifest.defined_types)
		.map_err(|error| syn::Error::new_spanned(item, error))?;
	verify_source_schema(item, &source_schema, &current.schema)?;
	let discriminator_value = history
		.identity
		.discriminator_value()
		.map_err(|error| syn::Error::new_spanned(item, error))?;
	Ok(SnapshotExpansion {
		discriminator_bytes: history.identity.discriminator_bytes,
		discriminator_value,
		schema: current.schema.clone(),
		defined_types: manifest.defined_types.clone(),
		manifest_prefix: manifest_prefix.to_owned(),
	})
}

/// Derive the reserved-`Migrate` ladder from the checked-in manifest.
///
/// Every enveloped account contract becomes a slot, in the manifest's
/// identity-sorted key order — the same order generated clients compose, so
/// the endpoint and its callers can never disagree about slot assignment.
/// Instruction and event contracts are skipped: only accounts migrate.
/// Returns an empty ladder when no manifest exists (the program has not
/// opted into migrations).
pub(crate) fn manifest_account_ladder(
	enum_name: &syn::Ident,
) -> syn::Result<(Vec<proc_macro2::Ident>, bool)> {
	let Some((program_dir, _prefix)) = discover_program_dir() else {
		return Ok((Vec::new(), true));
	};
	manifest_account_ladder_at(enum_name, &program_dir.join(MANIFEST_PATH))
}

/// Read and validate the manifest at `path` for diagnostics anchored at
/// `enum_name`.
///
/// Returns `None` when the file does not exist. Every reader that derives
/// macro output from the checked-in manifest shares this function so a hostile
/// or stale document is reported identically.
fn read_validated_manifest(
	enum_name: &syn::Ident,
	path: &std::path::Path,
) -> syn::Result<Option<Arc<MigrationManifest>>> {
	load_cached_manifest(path).map_err(|error| {
		match error {
			ManifestLoadError::Io(error) => {
				syn::Error::new_spanned(
					enum_name,
					format!(
						"the migration-aware discriminator cannot read {} ({error}); repair the \
						 file, or delete it if the program should not opt into migrations",
						path.display()
					),
				)
			}
			ManifestLoadError::Decode(error) => {
				syn::Error::new_spanned(
					enum_name,
					format!("invalid migration manifest {}: {error}", path.display()),
				)
			}
		}
	})
}

/// Instruction contracts the manifest records with a version envelope.
///
/// Returns each contract's discriminator value and Rust struct ident, in key
/// order. The generated entrypoint routes those variants through the struct's
/// `process_versioned`, so historical payloads are normalized before the
/// handler runs. Like the account ladder, the ident must resolve where the
/// dispatching enum is declared.
pub(crate) fn manifest_enveloped_instructions(
	enum_name: &syn::Ident,
) -> syn::Result<Vec<(u64, proc_macro2::Ident)>> {
	let program_dir = discover_program_dir().map(|(program_dir, _prefix)| program_dir);
	manifest_enveloped_instructions_in(enum_name, program_dir.as_deref())
}

/// Pure variant for tests: read enveloped instructions from the manifest
/// under `program_dir`, when a program directory was discovered.
fn manifest_enveloped_instructions_in(
	enum_name: &syn::Ident,
	program_dir: Option<&std::path::Path>,
) -> syn::Result<Vec<(u64, proc_macro2::Ident)>> {
	let Some(program_dir) = program_dir else {
		return Ok(Vec::new());
	};
	let Some(manifest) = read_validated_manifest(enum_name, &program_dir.join(MANIFEST_PATH))?
	else {
		return Ok(Vec::new());
	};

	let routed = manifest
		.contracts
		.values()
		.filter(|history| history.identity.kind == ContractKind::Instruction && history.envelope)
		.map(|history| {
			// Decoding parsed every key into a canonical identity.
			let value = history.identity.discriminator_value();
			let value = value.unwrap_or_else(|error| panic!("decoded manifest key: {error}"));
			(value, syn::Ident::new(&history.rust_name, enum_name.span()))
		})
		.collect();
	Ok(routed)
}

/// Pure variant for tests: derive the ladder and whether every contract in it
/// is at version `0` from the manifest at `path`.
fn manifest_account_ladder_at(
	enum_name: &syn::Ident,
	path: &std::path::Path,
) -> syn::Result<(Vec<proc_macro2::Ident>, bool)> {
	let Some(manifest) = read_validated_manifest(enum_name, path)? else {
		return Ok((Vec::new(), true));
	};

	let mut ladder = Vec::new();
	let mut all_v0 = true;
	for history in manifest
		.contracts
		.values()
		.filter(|history| history.identity.kind == ContractKind::Account)
	{
		if history.current_version() != Some(0) {
			all_v0 = false;
		}
		ladder.push(syn::Ident::new(&history.rust_name, enum_name.span()));
	}
	Ok((ladder, all_v0))
}

/// Verify that every contract named by a dispatch migration ladder is
/// recorded in the checked-in manifest, returning `true` when every named
/// contract is at version `0`.
///
/// The generated ladder calls `MigratableAccount`, so a contract with no
/// snapshot would otherwise fail later as an unsatisfied trait bound. Reporting
/// the `pina migrations create` remedy here keeps the failure mode identical to
/// a schema that opts into migrations without a snapshot.
pub(crate) fn verify_migration_contracts(
	enum_name: &syn::Ident,
	ladder: &[syn::Path],
) -> syn::Result<bool> {
	// Discover rather than trusting `CARGO_MANIFEST_DIR`: a Surfpool harness
	// that source-includes a cdylib-only program expands this macro with the
	// harness's manifest directory, so the raw environment value misses the
	// program's own manifest and reports a ladder the program does declare as
	// missing.
	let program_dir = discover_program_dir().map(|(dir, _)| dir);

	verify_ladder(enum_name, ladder, program_dir.as_deref())
}

/// Verify a dispatch migration ladder against the manifest under
/// `program_dir`, returning `true` when every contract in `ladder` is at
/// version `0`.
///
/// The manifest location is passed in rather than read from the environment so
/// every failure mode stays unit-testable.
fn verify_ladder(
	enum_name: &syn::Ident,
	ladder: &[syn::Path],
	program_dir: Option<&std::path::Path>,
) -> syn::Result<bool> {
	let Some(program_dir) = program_dir else {
		return Err(syn::Error::new_spanned(
			enum_name,
			"could not locate Cargo manifest for migration-aware dispatch",
		));
	};
	let path = program_dir.join(MANIFEST_PATH);
	let manifest = match load_cached_manifest(&path) {
		Ok(Some(manifest)) => manifest,
		// The diagnostics name the manifest by its fixed location, never by the
		// resolved path: an absolute path embeds the cargo target directory,
		// which differs between a normal build and a coverage build and would
		// make the emitted message unstable across environments.
		Ok(None) => {
			return Err(syn::Error::new_spanned(
				enum_name,
				"this program declares a migration ladder, but its `migrations/manifest.json` \
				 does not exist; run `pina migrations create`",
			));
		}
		Err(ManifestLoadError::Io(error)) => {
			return Err(syn::Error::new_spanned(
				enum_name,
				format!(
					"the migration ladder cannot be verified because `migrations/manifest.json` \
					 could not be read ({error}); run `pina migrations create` to regenerate it"
				),
			));
		}
		Err(ManifestLoadError::Decode(error)) => {
			return Err(syn::Error::new_spanned(
				enum_name,
				format!("invalid migration manifest `migrations/manifest.json`: {error}"),
			));
		}
	};

	require_ladder_contracts(&manifest, ladder)
}

/// Require every ladder entry to be a recorded migratable account contract,
/// returning `true` when every named contract is at version `0`.
fn require_ladder_contracts(
	manifest: &MigrationManifest,
	ladder: &[syn::Path],
) -> syn::Result<bool> {
	let mut all_v0 = true;
	for account in ladder {
		let name = account
			.segments
			.last()
			.expect("darling parses ladder entries as paths")
			.ident
			.to_string();

		let history = manifest
			.contract_for_source(ContractKind::Account, &name)
			.map_err(|error| syn::Error::new_spanned(account, error))?;
		if history.current_version() != Some(0) {
			all_v0 = false;
		}
	}

	Ok(all_v0)
}

fn verify_transition_files(
	item: &ItemStruct,
	program_dir: &std::path::Path,
	history: &ContractHistory,
) -> syn::Result<()> {
	for (number, version) in history.versions.iter().enumerate().skip(1) {
		let number = number as u32;
		let transition = version.transition.as_ref().ok_or_else(|| {
			syn::Error::new_spanned(
				item,
				format!("migration version {number} has no adjacent transition"),
			)
		})?;
		// Automatic transitions are synthesized directly from the manifest at
		// compile time and carry no checked-in Rust files on disk.
		if transition.mode == TransitionMode::Automatic {
			continue;
		}
		let path = program_dir.join(pina_abi::transition_path(
			&history.identity,
			number - 1,
			number,
		));
		let bytes = std::fs::read(&path).map_err(|error| {
			syn::Error::new_spanned(
				item,
				format!(
					"could not read migration transition {}: {error}",
					path.display()
				),
			)
		})?;
		if bytes
			.windows("TODO(pina-manual-migration)".len())
			.any(|window| window == b"TODO(pina-manual-migration)")
		{
			return Err(syn::Error::new_spanned(
				item,
				format!(
					"manual migration {} is unfinished; replace its TODO body and run `pina \
					 migrations create`",
					path.display()
				),
			));
		}
		let hash = pina_abi::sha256_normalized_source(&bytes);
		if transition.implementation_sha256.as_deref() != Some(hash.as_str()) {
			return Err(syn::Error::new_spanned(
				item,
				format!(
					"migration transition {} differs from its checked-in hash; run `pina \
					 migrations create`",
					path.display()
				),
			));
		}
	}
	Ok(())
}

fn source_max_size(
	schema: &DataSchema,
	header_size: usize,
	defined_types: &BTreeMap<String, DefinedTypeSchema>,
) -> Option<usize> {
	schema
		.maximum_payload_size_with_defined(defined_types)
		.and_then(|size| header_size.checked_add(size))
}

fn checked_total_size(
	size: Option<usize>,
	struct_name: &syn::Ident,
	message: &str,
) -> syn::Result<usize> {
	size.ok_or_else(|| syn::Error::new_spanned(struct_name, message))
}

fn uses_typed_manual(
	schema: &DataSchema,
	header_size: usize,
	defined_types: &BTreeMap<String, DefinedTypeSchema>,
) -> bool {
	source_max_size(schema, header_size, defined_types)
		.is_some_and(|size| size <= pina_abi::MAX_MIGRATION_WORKSPACE)
}

fn manual_transition_type_aliases(
	crate_path: &syn::Path,
	struct_name: &syn::Ident,
	from: u32,
	to: u32,
	current: u32,
	source_layout: LayoutKind,
	dest_layout: LayoutKind,
) -> proc_macro2::TokenStream {
	let source_ident = historical_struct_name(struct_name, from);
	let dest_ident = if to == current {
		struct_name.clone()
	} else {
		historical_struct_name(struct_name, to)
	};
	let from_alias = match source_layout {
		LayoutKind::Fixed => {
			quote! {
				pub(crate) type From = <super::super::#source_ident as #crate_path::PinaPodFixed>::Zc;
			}
		}
		LayoutKind::Compact => {
			let source_ref = format_ident!("{}Ref", source_ident);
			quote! {
				pub(crate) type From<'a> = super::super::#source_ref<'a>;
			}
		}
	};
	let to_aliases = match dest_layout {
		LayoutKind::Fixed => {
			quote! {
				pub(crate) type To = <super::super::#dest_ident as #crate_path::PinaPodFixed>::Zc;
			}
		}
		LayoutKind::Compact => {
			let dest_patch = format_ident!("{}Patch", dest_ident);
			quote! {
				pub(crate) type To = super::super::#dest_ident;
				pub(crate) type ToPatch<'a> = super::super::#dest_patch<'a>;
				pub(crate) type Writer<'a> = #crate_path::CompactMigrationWriter<'a, super::super::#dest_ident>;
			}
		}
	};

	quote! {
		#from_alias
		#to_aliases
	}
}

#[allow(
	clippy::too_many_arguments,
	reason = "historical struct synthesis takes the validated contract metadata directly"
)]
fn historical_struct(
	crate_path: &syn::Path,
	struct_name: &syn::Ident,
	version: &pina_abi::SchemaVersion,
	number: u32,
	discriminator_bytes: u8,
	version_bytes: usize,
	defined_types: &BTreeMap<String, DefinedTypeSchema>,
	visibility: &syn::Visibility,
) -> syn::Result<proc_macro2::TokenStream> {
	let name = historical_struct_name(struct_name, number);
	let discriminator_bytes = usize::from(discriminator_bytes);
	// Account histories borrow the account's visibility so the generated
	// versioned view can read their payload fields without widening the source
	// account's API. Instruction and event histories stay private; only their
	// internal migrators use them.
	let fields = version
		.schema
		.fields
		.iter()
		.map(|field| {
			let name = syn::parse_str::<syn::Ident>(&field.name).map_err(|error| {
				syn::Error::new_spanned(
					struct_name,
					format!("invalid historical field `{}`: {error}", field.name),
				)
			})?;
			let ty = abi_type_tokens(&field.rust_type, crate_path, struct_name)?;
			Ok(quote!(#visibility #name: #ty))
		})
		.collect::<syn::Result<Vec<_>>>()?;
	let physical = version
		.schema
		.physical_with_defined(defined_types)
		.map_err(|error| syn::Error::new_spanned(struct_name, error))?;
	let (attribute, envelope_attr, proof) = match (version.schema.layout, &physical) {
		(LayoutKind::Fixed, PhysicalLayout::Fixed { size, .. }) => {
			let payload_size = usize::try_from(*size).map_err(|_| {
				syn::Error::new_spanned(struct_name, "historical fixed schema exceeds usize")
			})?;
			let expected_size = discriminator_bytes
				.checked_add(version_bytes)
				.and_then(|header| header.checked_add(payload_size))
				.ok_or_else(|| {
					syn::Error::new_spanned(struct_name, "historical schema size overflowed")
				})?;
			(
				quote!(#[pinapod(crate = #crate_path::pinapod, no_inherent)]),
				quote!(#[pinapod(skip_accessor)]),
				quote! {
					const _: () = {
						::core::assert!(::core::mem::size_of::<<#name as #crate_path::PinaPodFixed>::Zc>() == #expected_size);
					};
				},
			)
		}
		(
			LayoutKind::Compact,
			PhysicalLayout::Compact {
				fields: compact_fields,
				header_size,
				maximum_size,
				tail_alignment,
				..
			},
		) => {
			let envelope_size =
				discriminator_bytes
					.checked_add(version_bytes)
					.ok_or_else(|| {
						syn::Error::new_spanned(
							struct_name,
							"historical compact envelope overflowed",
						)
					})?;
			let header_size = usize::try_from(*header_size)
				.ok()
				.and_then(|size| envelope_size.checked_add(size))
				.ok_or_else(|| {
					syn::Error::new_spanned(struct_name, "historical compact header overflowed")
				})?;
			let maximum_size = usize::try_from(*maximum_size)
				.ok()
				.and_then(|size| envelope_size.checked_add(size))
				.ok_or_else(|| {
					syn::Error::new_spanned(struct_name, "historical compact maximum overflowed")
				})?;
			let tail_alignment = usize::try_from(*tail_alignment).map_err(|_| {
				syn::Error::new_spanned(struct_name, "historical compact alignment exceeds usize")
			})?;
			let tails: Vec<_> = compact_fields
				.iter()
				.filter_map(|field| field.tail.as_ref().map(|tail| (&field.name, tail)))
				.collect();
			let projected_bytes = if tails.iter().any(|(_, tail)| tail.optional) {
				quote!()
			} else {
				let count_args: Vec<_> = tails
					.iter()
					.map(|(field_name, _)| format_ident!("{field_name}_count"))
					.collect();
				let checks_and_adds: Vec<_> = tails
					.iter()
					.zip(&count_args)
					.map(|((_, tail), count)| {
						let capacity = usize::try_from(tail.capacity).unwrap_or(usize::MAX);
						let elem_size = usize::try_from(tail.element_size).unwrap_or(usize::MAX);
						quote! {
							if #count > #capacity {
								return Err(#crate_path::ProgramError::InvalidAccountData);
							}
							let tail_size = #count
								.checked_mul(#elem_size)
								.ok_or(#crate_path::ProgramError::InvalidAccountData)?;
							size = size
								.checked_add(tail_size)
								.ok_or(#crate_path::ProgramError::InvalidAccountData)?;
						}
					})
					.collect();
				let allow_large_stack = crate::support::host_allow_large_stack_frames();
				quote! {
					#[allow(dead_code)]
					#allow_large_stack
					impl #name {
						pub fn projected_bytes(
							#(#count_args: usize),*
						) -> ::core::result::Result<usize, #crate_path::ProgramError> {
							let mut size = <Self as #crate_path::PinaPodCompact>::HEADER_SIZE;
							#(#checks_and_adds)*
							Ok(size)
						}
					}
				}
			};
			(
				quote!(#[pinapod(crate = #crate_path::pinapod, compact, no_inherent)]),
				quote!(#[pinapod(skip_accessor, skip_patch)]),
				quote! {
					const _: () = {
						::core::assert!(<#name as #crate_path::PinaPodCompact>::HEADER_SIZE == #header_size);
						::core::assert!(<#name as #crate_path::PinaPodCompact>::MIN_SIZE == #header_size);
						::core::assert!(<#name as #crate_path::PinaPodCompact>::MAX_SIZE == #maximum_size);
						::core::assert!(<#name as #crate_path::PinaPodCompact>::TAIL_ALIGNMENT == #tail_alignment);
					};

					#projected_bytes
				},
			)
		}
		_ => {
			return Err(syn::Error::new_spanned(
				struct_name,
				"historical schema physical descriptor does not match its layout family",
			));
		}
	};

	Ok(quote! {
		#[allow(dead_code)]
		#[doc(hidden)]
		#[derive(#crate_path::pinapod::PinaPod)]
		#attribute
		#visibility struct #name {
			#envelope_attr
			discriminator: [u8; #discriminator_bytes],
			#envelope_attr
			migration_version: [u8; #version_bytes],
			#(#fields,)*
		}

		#proof
	})
}

fn historical_struct_name(struct_name: &syn::Ident, version: u32) -> syn::Ident {
	format_ident!("__PinaMigration{}V{}", struct_name, version)
}

fn versioned_enum_name(struct_name: &syn::Ident) -> syn::Ident {
	format_ident!("{}Versioned", struct_name)
}

fn versioned_variant_name(version: u32) -> syn::Ident {
	format_ident!("V{}", version)
}

fn abi_type_tokens(
	rust_type: &str,
	crate_path: &syn::Path,
	span: &syn::Ident,
) -> syn::Result<proc_macro2::TokenStream> {
	let ty = syn::parse_str::<syn::Type>(rust_type).map_err(|error| {
		syn::Error::new_spanned(
			span,
			format!("invalid historical type `{rust_type}`: {error}"),
		)
	})?;
	render_abi_type(&ty, crate_path, span)
}

fn render_abi_type(
	ty: &syn::Type,
	crate_path: &syn::Path,
	span: &syn::Ident,
) -> syn::Result<proc_macro2::TokenStream> {
	match ty {
		syn::Type::Array(array) => {
			let element = render_abi_type(&array.elem, crate_path, span)?;
			let length = &array.len;
			Ok(quote!([#element; #length]))
		}
		syn::Type::Path(path) if path.qself.is_none() => {
			let segment = path.path.segments.last().ok_or_else(|| {
				syn::Error::new_spanned(span, "historical type path cannot be empty")
			})?;
			let ident = &segment.ident;
			let arguments = match &segment.arguments {
				syn::PathArguments::None => quote!(),
				syn::PathArguments::AngleBracketed(arguments) => {
					let rendered = arguments
						.args
						.iter()
						.map(|argument| {
							match argument {
								syn::GenericArgument::Type(ty) => {
									render_abi_type(ty, crate_path, span)
								}
								other => Ok(quote!(#other)),
							}
						})
						.collect::<syn::Result<Vec<_>>>()?;
					quote!(<#(#rendered),*>)
				}
				syn::PathArguments::Parenthesized(_) => {
					return Err(syn::Error::new_spanned(
						span,
						"function-like historical field types are unsupported",
					));
				}
			};
			let name = ident.to_string();
			if name == "Option" {
				Ok(quote!(::core::option::Option #arguments))
			} else if matches!(
				name.as_str(),
				"Address"
					| "String" | "Vec"
					| "PodString" | "PodVec"
					| "PodOption" | "PodBool"
					| "PodU16" | "PodU32"
					| "PodU64" | "PodU128"
					| "PodI16" | "PodI32"
					| "PodI64" | "PodI128"
			) {
				Ok(quote!(#crate_path::#ident #arguments))
			} else {
				let leading_colon = &path.path.leading_colon;
				let prefix: Vec<&syn::Ident> = path
					.path
					.segments
					.iter()
					.take(path.path.segments.len().saturating_sub(1))
					.map(|seg| &seg.ident)
					.collect();
				Ok(quote!(#leading_colon #(#prefix ::)* #ident #arguments))
			}
		}
		_ => {
			Err(syn::Error::new_spanned(
				span,
				"unsupported historical ABI field type",
			))
		}
	}
}

fn verify_source_schema(
	item: &ItemStruct,
	actual: &DataSchema,
	expected: &DataSchema,
) -> syn::Result<()> {
	// A respelling that stores the same bytes (`PodU64` for `u64`) still
	// matches the recorded snapshot.
	if actual.same_wire(expected) {
		return Ok(());
	}

	Err(syn::Error::new_spanned(
		item,
		format!(
			"migration-aware schema `{}` differs from its checked-in snapshot; run `pina \
			 migrations create` and review the generated transition",
			item.ident
		),
	))
}

#[cfg(test)]
mod tests {
	use std::path::Path;

	use pina_abi::ContractIdentity;
	use pina_abi::ContractKind;
	use pina_abi::MigrationAuto;
	use pina_abi::MigrationManifest;
	use pina_abi::MigrationVersionType;
	use pina_abi::SchemaVersion;
	use pina_abi::Transition;
	use tempfile::TempDir;

	use super::*;

	fn manifest_for(
		item: &ItemStruct,
		kind: ContractKind,
		auto: MigrationAuto,
	) -> MigrationManifest {
		let schema = pina_abi::data_schema(item, LayoutKind::Fixed)
			.unwrap_or_else(|error| panic!("test schema: {error}"));
		let identity = ContractIdentity::try_new(kind, 1, 1)
			.unwrap_or_else(|error| panic!("test identity: {error}"));
		let key = identity.key();
		let mut manifest = MigrationManifest::new("program".to_owned(), MigrationVersionType::U8);
		manifest.auto = auto;
		let history = ContractHistory {
			identity,
			rust_name: item.ident.to_string(),
			envelope: true,
			versions: vec![SchemaVersion {
				schema,
				process: None,
				transition: None,
			}],
		};
		manifest.contracts.insert(key, history);
		manifest
	}

	fn item_struct(name: &str) -> ItemStruct {
		syn::parse_str(&format!("struct {name} {{ value: u64 }}"))
			.unwrap_or_else(|error| panic!("test item: {error}"))
	}

	fn test_schema(item: &ItemStruct) -> pina_abi::DataSchema {
		let schema = pina_abi::data_schema(item, LayoutKind::Fixed);
		schema.unwrap_or_else(|error| panic!("schema: {error}"))
	}

	fn test_account_identity() -> ContractIdentity {
		let identity = ContractIdentity::try_new(ContractKind::Account, 1, 1);
		identity.unwrap_or_else(|error| panic!("identity: {error}"))
	}

	fn canonical_root(temp: &TempDir) -> PathBuf {
		let root = std::fs::canonicalize(temp.path());
		root.unwrap_or_else(|error| panic!("root: {error}"))
	}

	/// A manifest whose contract carries an adjacent transition, with the
	/// transition source `body` written to the path the macro reads.
	fn manifest_with_transition(
		root: &Path,
		item: &ItemStruct,
		mode: TransitionMode,
		body: &[u8],
		record_hash_of: Option<&[u8]>,
	) -> MigrationManifest {
		let schema = test_schema(item);
		let identity = test_account_identity();
		let path = root.join(pina_abi::transition_path(&identity, 0, 1));
		let parent = path.parent().unwrap_or_else(|| panic!("no parent"));
		std::fs::create_dir_all(parent).unwrap_or_else(|error| panic!("dir: {error}"));
		std::fs::write(&path, body).unwrap_or_else(|error| panic!("write transition: {error}"));
		let history = ContractHistory {
			identity,
			rust_name: item.ident.to_string(),
			envelope: true,
			versions: vec![
				SchemaVersion {
					schema: schema.clone(),
					process: None,
					transition: None,
				},
				SchemaVersion {
					schema,
					process: None,
					transition: Some(Transition {
						mode,
						renames: Vec::new(),
						implementation_sha256: Some(pina_abi::sha256_bytes(
							record_hash_of.unwrap_or(body),
						)),
					}),
				},
			],
		};
		let key = history.identity.key();
		let mut manifest = MigrationManifest::new("program".to_owned(), MigrationVersionType::U8);
		manifest.contracts.insert(key, history);
		manifest
	}

	#[test]
	fn an_unfinished_manual_transition_names_the_create_remedy() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp: {error}"));
		let root = canonical_root(&temp);
		let item = item_struct("State");
		let body = b"fn migrate() { /* TODO(pina-manual-migration) */ }";
		let manifest = manifest_with_transition(&root, &item, TransitionMode::Manual, body, None);
		let history = manifest.contracts.values().next().unwrap();

		let error =
			verify_transition_files(&item, &root, history).expect_err("a TODO body is unfinished");
		let message = error.to_string();
		assert!(message.contains("is unfinished"), "message: {message}");
		assert!(
			message.contains("pina migrations create"),
			"message: {message}"
		);
	}

	#[test]
	fn a_transition_whose_hash_drifted_names_the_create_remedy() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp: {error}"));
		let root = canonical_root(&temp);
		let item = item_struct("State");
		// The file on disk is finished, but the manifest recorded the hash of
		// different bytes, so the checked-in pin no longer matches.
		let manifest = manifest_with_transition(
			&root,
			&item,
			TransitionMode::Manual,
			b"fn migrate() {}",
			Some(b"fn migrate() { /* other */ }"),
		);
		let history = manifest.contracts.values().next().unwrap();

		let error = verify_transition_files(&item, &root, history)
			.expect_err("a drifted transition is rejected");
		let message = error.to_string();
		assert!(
			message.contains("differs from its checked-in hash"),
			"message: {message}"
		);
		assert!(
			message.contains("pina migrations create"),
			"message: {message}"
		);
	}

	#[test]
	fn a_schema_drifted_from_its_snapshot_names_the_create_remedy() {
		let item = item_struct("State");
		let parsed = syn::parse_str::<ItemStruct>("struct State { value: u32 }");
		let other = parsed.unwrap_or_else(|error| panic!("other: {error}"));
		let expected = test_schema(&other);
		let actual = test_schema(&item);

		let error = verify_source_schema(&item, &actual, &expected)
			.expect_err("a changed field type is schema drift");
		let message = error.to_string();
		assert!(
			message.contains("differs from its checked-in snapshot"),
			"message: {message}"
		);
		assert!(
			message.contains("pina migrations create"),
			"message: {message}"
		);
	}

	/// A respelling that stores the same bytes still matches its snapshot.
	#[test]
	fn a_wire_equivalent_respelling_matches_its_snapshot() {
		let item = item_struct("State");
		let parsed = syn::parse_str::<ItemStruct>("struct State { value: PodU64 }");
		let respelled = parsed.unwrap_or_else(|error| panic!("respelled: {error}"));
		let result = verify_source_schema(&item, &test_schema(&respelled), &test_schema(&item));
		assert!(result.is_ok(), "a respelling is not drift");
	}

	fn gate_contract(
		kind: ContractKind,
		discriminator: u64,
		version_count: usize,
	) -> ContractHistory {
		gate_contract_with_fields(kind, discriminator, version_count, "value: u64")
	}

	/// A contract whose recorded schema declares no user fields.
	///
	/// Zero-field instructions are the only dispatch the envelope gate covers:
	/// a payload instruction's own parse validates its version byte.
	fn gate_zero_field_contract(
		kind: ContractKind,
		discriminator: u64,
		version_count: usize,
	) -> ContractHistory {
		gate_contract_with_fields(kind, discriminator, version_count, "")
	}

	fn gate_contract_with_fields(
		kind: ContractKind,
		discriminator: u64,
		version_count: usize,
		fields: &str,
	) -> ContractHistory {
		let identity = ContractIdentity::try_new(kind, 1, discriminator)
			.unwrap_or_else(|error| panic!("test identity: {error}"));
		let source = if fields.is_empty() {
			"struct Placeholder {}".to_owned()
		} else {
			format!("struct Placeholder {{ {fields} }}")
		};
		let item: syn::ItemStruct =
			syn::parse_str(&source).unwrap_or_else(|error| panic!("test item: {error}"));
		let schema = pina_abi::data_schema(&item, LayoutKind::Fixed)
			.unwrap_or_else(|error| panic!("test schema: {error}"));
		// Only instruction contracts record a process; the encode path
		// requires one on their first version.
		let process = (kind == ContractKind::Instruction).then_some(pina_abi::ProcessContract {
			accounts: Vec::new(),
		});
		ContractHistory {
			identity,
			rust_name: "Placeholder".to_owned(),
			envelope: true,
			versions: (0..version_count)
				.map(|number| {
					SchemaVersion {
						schema: schema.clone(),
						process: process.clone(),
						// Version zero carries no transition; every later
						// version records its (never-executed) adjacent step.
						transition: (number > 0).then_some(pina_abi::Transition {
							mode: pina_abi::TransitionMode::Automatic,
							renames: Vec::new(),
							implementation_sha256: None,
						}),
					}
				})
				.collect(),
		}
	}

	fn write_gate_manifest(dir: &Path, contracts: &[ContractHistory]) -> PathBuf {
		let mut manifest = MigrationManifest::new("program".to_owned(), MigrationVersionType::U8);
		for contract in contracts {
			manifest
				.contracts
				.insert(contract.identity.key(), contract.clone());
		}
		write_manifest(dir, &encode(&manifest))
	}

	fn gate_at(path: &Path) -> Option<Vec<(u64, u32)>> {
		let enum_name = syn::Ident::new("Instruction", proc_macro2::Span::call_site());
		instruction_envelope_gate_at(&enum_name, path)
			.unwrap_or_else(|error| panic!("resolve gate: {error}"))
			.map(|gate| gate.versions)
	}

	#[test]
	fn envelope_gate_pins_only_instruction_contracts_to_their_newest_version() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let path = write_gate_manifest(
			temp.path(),
			&[
				// A three-version zero-field instruction ladder pins its
				// newest version.
				gate_zero_field_contract(ContractKind::Instruction, 0, 3),
				// A single-version zero-field instruction pins version zero.
				gate_zero_field_contract(ContractKind::Instruction, 5, 1),
				// A payload instruction validates its own version byte in the
				// generated parse, so it is not gated at dispatch.
				gate_contract(ContractKind::Instruction, 6, 1),
				// An instruction recorded without an envelope has no version
				// byte to gate.
				ContractHistory {
					envelope: false,
					..gate_zero_field_contract(ContractKind::Instruction, 8, 1)
				},
				// Events and accounts are enveloped too, but they are not
				// dispatched through the instruction space.
				gate_contract(ContractKind::Event, 9, 1),
				gate_contract(ContractKind::Account, 7, 1),
			],
		);

		assert_eq!(gate_at(&path), Some(vec![(0, 2), (5, 0)]));
	}

	/// A manifest that cannot be read or decoded must fail the build with the
	/// manifest path and remedy, not silently drop the gate and let a
	/// zero-field instruction accept any version byte again.
	#[test]
	fn envelope_gate_fails_closed_on_a_broken_manifest() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));

		// Unreadable: the path is a directory, so `read` fails with something
		// other than NotFound.
		let unreadable = temp.path().join("migrations").join("manifest.json");
		std::fs::create_dir_all(&unreadable).unwrap_or_else(|error| panic!("mkdir: {error}"));
		let enum_name = syn::Ident::new("Instruction", proc_macro2::Span::call_site());
		let error = instruction_envelope_gate_at(&enum_name, &unreadable)
			.err()
			.map(|error| error.to_string());
		assert!(
			error
				.as_deref()
				.is_some_and(|error| error.contains("cannot read")),
			"the error must name the read failure, got: {error:?}"
		);

		// Undecodable: valid JSON that is not a manifest.
		let directory = temp.path().join("broken");
		std::fs::create_dir_all(&directory).unwrap_or_else(|error| panic!("mkdir: {error}"));
		let path = directory.join("manifest.json");
		std::fs::write(&path, b"{\"unexpected\": true}")
			.unwrap_or_else(|error| panic!("write: {error}"));
		let error = instruction_envelope_gate_at(&enum_name, &path)
			.err()
			.map(|error| error.to_string());
		assert!(
			error
				.as_deref()
				.is_some_and(|error| error.contains("invalid migration manifest")),
			"the error must name the manifest, got: {error:?}"
		);
	}

	/// A manifest that reaches `decode_manifest` but cannot be decoded must
	/// fail the build with the manifest path named rather than panic or let
	/// the declaration fall through to the plain, ungated parser.
	#[test]
	fn manifest_read_rejects_an_undecodable_document() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		// Valid JSON with a malformed manifest body: `decode_manifest` fails.
		let path = write_manifest(
			temp.path(),
			br#"{"abiVersion":"not-a-version","programId":"x","versionType":"u8","contracts":{}}"#,
		);

		let item: syn::ItemStruct = syn::parse_quote!(
			struct State {
				value: u64,
			}
		);
		let error = read_manifest_at(&item, temp.path())
			.err()
			.map(|error| error.to_string());
		assert!(
			error
				.as_deref()
				.is_some_and(|error| error.contains("invalid migration manifest")),
			"the error must name the manifest, got: {error:?}"
		);
		let _ = path;
	}

	/// A manifest key whose width disagrees with its hex must fail the build
	/// rather than silently leaving a zero-field instruction ungated.
	#[test]
	fn envelope_gate_rejects_an_unresolvable_discriminator() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let mut manifest = MigrationManifest::new("program".to_owned(), MigrationVersionType::U8);
		let history = gate_zero_field_contract(ContractKind::Instruction, 1, 1);
		manifest.contracts.insert(history.identity.key(), history);

		// Re-file the contract under a key claiming two discriminator bytes
		// for one byte of hex: the key is the identity, so it cannot resolve.
		let value = serde_json::from_slice::<serde_json::Value>(&encode(&manifest));
		let mut value = value.unwrap_or_else(|error| panic!("re-decode: {error}"));
		let contracts = value["contracts"].as_object_mut();
		let contracts = contracts.unwrap_or_else(|| panic!("contracts is an object"));
		let entry = contracts.remove("instruction:1:01");
		let entry = entry.unwrap_or_else(|| panic!("the manifest has one contract"));
		contracts.insert("instruction:2:01".to_owned(), entry);
		let path = write_manifest(
			temp.path(),
			&serde_json::to_vec(&value).unwrap_or_else(|error| panic!("re-encode: {error}")),
		);

		let enum_name = syn::Ident::new("Instruction", proc_macro2::Span::call_site());
		for error in [
			instruction_envelope_gate_at(&enum_name, &path)
				.err()
				.map(|error| error.to_string()),
			manifest_enveloped_instructions_in(&enum_name, Some(temp.path()))
				.err()
				.map(|error| error.to_string()),
		] {
			assert!(
				error
					.as_deref()
					.is_some_and(|error| error.contains("invalid migration manifest")),
				"the error must name the manifest, got: {error:?}"
			);
		}
	}

	/// The entrypoint routes exactly the instructions recorded with an
	/// envelope, keyed by discriminator value.
	#[test]
	fn enveloped_instructions_exclude_snapshot_only_contracts() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let enum_name = syn::Ident::new("Instruction", proc_macro2::Span::call_site());
		// Neither an undiscovered program nor a missing manifest routes anything.
		let undiscovered = manifest_enveloped_instructions_in(&enum_name, None);
		let undiscovered = undiscovered.unwrap_or_else(|error| panic!("no program: {error}"));
		assert_eq!(undiscovered, Vec::new());
		let absent = manifest_enveloped_instructions_in(&enum_name, Some(temp.path()));
		let absent = absent.unwrap_or_else(|error| panic!("absent manifest: {error}"));
		assert_eq!(absent, Vec::new());

		write_gate_manifest(
			temp.path(),
			&[
				gate_contract(ContractKind::Instruction, 2, 2),
				ContractHistory {
					envelope: false,
					..gate_contract(ContractKind::Instruction, 3, 1)
				},
				gate_contract(ContractKind::Account, 4, 1),
			],
		);
		let routed = manifest_enveloped_instructions_in(&enum_name, Some(temp.path()));
		let routed = routed.unwrap_or_else(|error| panic!("routes: {error}"));
		let routed = routed
			.into_iter()
			.map(|(value, ident)| (value, ident.to_string()))
			.collect::<Vec<_>>();
		assert_eq!(routed, vec![(2, "Placeholder".to_owned())]);
	}

	/// Every instruction contract whose recorded newest version records no
	/// user fields is gated; one with fields is not.
	#[test]
	fn envelope_gate_covers_only_zero_field_instructions() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let path = write_gate_manifest(
			temp.path(),
			&[
				gate_zero_field_contract(ContractKind::Instruction, 1, 2),
				gate_contract(ContractKind::Instruction, 2, 2),
			],
		);

		assert_eq!(gate_at(&path), Some(vec![(1, 1)]));
	}

	#[test]
	fn envelope_gate_is_absent_without_a_manifest_or_instruction_contracts() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));

		// No manifest file: the program never opted into envelopes.
		assert!(gate_at(&temp.path().join(MANIFEST_PATH)).is_none());

		// A manifest with no instruction contracts leaves the plain parser.
		let path = write_gate_manifest(temp.path(), &[gate_contract(ContractKind::Account, 1, 1)]);
		assert!(gate_at(&path).is_none());

		// A payload instruction is not gated: its parse checks the version.
		let path = write_gate_manifest(
			temp.path(),
			&[gate_contract(ContractKind::Instruction, 2, 1)],
		);
		assert!(gate_at(&path).is_none());
	}

	#[test]
	fn envelope_gate_implementation_renders_the_fail_closed_check() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let path = write_gate_manifest(
			temp.path(),
			&[gate_zero_field_contract(ContractKind::Instruction, 0, 1)],
		);
		let gate = instruction_envelope_gate_at(
			&syn::Ident::new("Instruction", proc_macro2::Span::call_site()),
			&path,
		)
		.unwrap_or_else(|error| panic!("resolve gate: {error}"))
		.unwrap_or_else(|| panic!("an instruction contract must produce a gate"));
		let crate_path: syn::Path = syn::parse_quote!(::pina);
		let enum_name: syn::Ident = syn::parse_quote!(Instruction);
		let primitive: syn::Path = syn::parse_quote!(u8);
		let rendered = gate
			.implementation(&crate_path, &enum_name, &primitive)
			.to_string();

		// A missing version byte is a wrong-width error; an unknown version is
		// the same typed error the payload path returns.
		assert!(
			rendered.contains("__pina_instruction_envelope_current"),
			"rendered: {rendered}"
		);
		assert!(
			rendered.contains("InvalidInstructionData"),
			"rendered: {rendered}"
		);
		assert!(
			rendered.contains("InvalidMigrationVersion"),
			"rendered: {rendered}"
		);

		let item_enum: syn::ItemEnum = syn::parse_quote! {
			pub enum Instruction {
				Ping = 0,
			}
		};
		let expanded = crate::discriminator::expand_with_envelope_gate(
			quote::quote!(entrypoint),
			item_enum,
			Some(&gate),
		)
		.to_string();
		assert!(
			expanded.contains("__pina_instruction_envelope_current"),
			"expanded: {expanded}"
		);
		assert!(
			expanded.contains("parse_instruction"),
			"expanded: {expanded}"
		);
	}

	#[test]
	fn explicit_token_opts_in_for_every_kind() {
		for kind in ContractKind::ALL {
			assert_eq!(
				resolve_opt_in(&item_struct("State"), kind, Some(true), None)
					.unwrap_or_else(|error| panic!("explicit opt-in: {error}")),
				Coverage::Envelope
			);
		}
	}

	#[test]
	fn manifest_auto_policy_records_unannotated_declarations() {
		for kind in ContractKind::ALL {
			let item = item_struct("State");
			let manifest = manifest_for(&item, kind, MigrationAuto::all());
			// Auto envelopes accounts and events, but records an instruction
			// without an envelope.
			let expected = if kind == ContractKind::Instruction {
				Coverage::Snapshot
			} else {
				Coverage::Envelope
			};
			assert_eq!(
				resolve_opt_in(&item, kind, None, Some(&manifest))
					.unwrap_or_else(|error| panic!("auto opt-in: {error}")),
				expected
			);

			// A policy for another kind leaves an unrecorded declaration opted
			// out.
			let other = ContractKind::ALL
				.into_iter()
				.find(|candidate| *candidate != kind)
				.unwrap_or_else(|| panic!("a second kind exists"));
			let mut policy = MigrationAuto::none();
			policy.add(other);
			let manifest = manifest_for(&item_struct("Unrelated"), kind, policy);
			assert_eq!(
				resolve_opt_in(&item, kind, None, Some(&manifest))
					.unwrap_or_else(|error| panic!("uncovered kind: {error}")),
				Coverage::None
			);
		}
	}

	#[test]
	fn missing_manifest_has_no_auto_policy() {
		assert_eq!(
			resolve_opt_in(&item_struct("State"), ContractKind::Account, None, None)
				.unwrap_or_else(|error| panic!("absent policy: {error}")),
			Coverage::None
		);
	}

	#[test]
	fn disabled_override_wins_over_auto_and_is_rejected_once_enveloped() {
		for kind in ContractKind::ALL {
			let item = item_struct("State");
			let manifest = manifest_for(&item, kind, MigrationAuto::all());

			// Not recorded: the explicit override stands even under auto.
			let other = item_struct("Other");
			assert_eq!(
				resolve_opt_in(&other, kind, Some(false), Some(&manifest))
					.unwrap_or_else(|error| panic!("explicit opt-out: {error}")),
				Coverage::None
			);

			// Recorded: removing the envelope is a deliberate wire-format change.
			let error = resolve_opt_in(&item, kind, Some(false), Some(&manifest))
				.expect_err("a recorded contract cannot opt out silently");
			let message = error.to_string();
			assert!(
				message.contains("wire-format change"),
				"unexpected message: {message}"
			);
			assert!(
				message.contains("must record deliberately"),
				"unexpected message: {message}"
			);
		}

		// An instruction recorded without an envelope carries no version byte,
		// so opting it out of the snapshot changes nothing on the wire.
		let item = item_struct("State");
		let mut manifest = manifest_for(&item, ContractKind::Instruction, MigrationAuto::all());
		for history in manifest.contracts.values_mut() {
			history.envelope = false;
		}
		let coverage = resolve_opt_in(
			&item,
			ContractKind::Instruction,
			Some(false),
			Some(&manifest),
		);
		let coverage = coverage.unwrap_or_else(|error| panic!("snapshot opt-out: {error}"));
		assert_eq!(coverage, Coverage::None);
	}

	/// A recorded envelope never disappears silently: a declaration the
	/// policy stopped covering fails the build instead of expanding bare.
	#[test]
	fn an_uncovered_declaration_cannot_drop_a_recorded_envelope() {
		let item = item_struct("State");
		let manifest = manifest_for(&item, ContractKind::Account, MigrationAuto::none());
		let error = resolve_opt_in(&item, ContractKind::Account, None, Some(&manifest)).err();
		let error = error.map(|error| error.to_string());
		assert!(
			error
				.as_deref()
				.is_some_and(|error| error.contains("records it with a version envelope")),
			"got: {error:?}"
		);
	}

	#[test]
	fn manifest_records_do_not_opt_in_uncovered_kinds() {
		let item = item_struct("State");
		let manifest = manifest_for(&item, ContractKind::Instruction, MigrationAuto::none());
		// Auto does not cover accounts, so an unannotated account stays out even
		// though the manifest holds another contract.
		assert_eq!(
			resolve_opt_in(&item, ContractKind::Account, None, Some(&manifest))
				.unwrap_or_else(|error| panic!("uncovered account: {error}")),
			Coverage::None
		);
	}

	/// Resolve an unannotated instruction under an auto policy against a
	/// manifest whose recorded snapshot is `recorded`.
	fn resolve_snapshot(
		source: &str,
		recorded: &str,
		envelope: bool,
	) -> syn::Result<Option<MigrationExpansion>> {
		let item = item_struct(source);
		let recorded = item_struct(recorded);
		let mut manifest = manifest_for(&recorded, ContractKind::Instruction, MigrationAuto::all());
		for history in manifest.contracts.values_mut() {
			history.envelope = envelope;
			history.rust_name = source.to_owned();
		}
		resolve_expansion(
			&item,
			ContractKind::Instruction,
			LayoutKind::Fixed,
			None,
			Some(&manifest),
			Path::new("program-root"),
			"",
		)
	}

	/// A snapshot is compared against the source's own schema, so a source
	/// field outside the closed grammar fails where it is declared.
	#[test]
	fn a_snapshot_rejects_a_source_outside_the_schema_grammar() {
		let recorded = item_struct("State");
		let mut manifest = manifest_for(&recorded, ContractKind::Instruction, MigrationAuto::all());
		for history in manifest.contracts.values_mut() {
			history.envelope = false;
		}
		let item = syn::parse_str::<ItemStruct>("struct State { value: Unknown }");
		let item = item.unwrap_or_else(|error| panic!("test item: {error}"));
		let error = verify_snapshot(
			&item,
			ContractKind::Instruction,
			LayoutKind::Fixed,
			&manifest,
			"",
		);
		assert!(error.is_err(), "an unsupported source field must fail");
	}

	#[test]
	fn a_snapshot_only_instruction_expands_without_migration_code() {
		let expansion = resolve_snapshot("State", "State", false);
		let expansion = expansion.unwrap_or_else(|error| panic!("matching snapshot: {error}"));
		assert!(expansion.is_none());
	}

	#[test]
	fn a_snapshot_only_instruction_fails_the_build_when_it_drifts() {
		let item: ItemStruct = syn::parse_quote!(
			struct State {
				value: u64,
				memo: u16,
			}
		);
		let mut manifest = manifest_for(
			&item_struct("State"),
			ContractKind::Instruction,
			MigrationAuto::all(),
		);
		for history in manifest.contracts.values_mut() {
			history.envelope = false;
		}
		let error = resolve_expansion(
			&item,
			ContractKind::Instruction,
			LayoutKind::Fixed,
			None,
			Some(&manifest),
			Path::new("program-root"),
			"",
		)
		.err()
		.map(|error| error.to_string());
		assert!(
			error
				.as_deref()
				.is_some_and(|error| error.contains("differs from its checked-in snapshot")),
			"got: {error:?}"
		);
	}

	#[test]
	fn a_snapshot_only_instruction_needs_its_snapshot_and_no_envelope() {
		let item = item_struct("State");
		let manifest = MigrationManifest {
			auto: MigrationAuto::all(),
			..MigrationManifest::new("program".to_owned(), MigrationVersionType::U8)
		};
		let missing = resolve_expansion(
			&item,
			ContractKind::Instruction,
			LayoutKind::Fixed,
			None,
			Some(&manifest),
			Path::new("program-root"),
			"",
		)
		.err()
		.map(|error| error.to_string());
		assert!(
			missing
				.as_deref()
				.is_some_and(|error| error.contains("pina migrations create")),
			"got: {missing:?}"
		);

		// Dropping the `migrations` token from an enveloped instruction must
		// not silently strip its version byte.
		let error = resolve_snapshot("State", "State", true)
			.err()
			.map(|error| error.to_string());
		assert!(
			error
				.as_deref()
				.is_some_and(|error| error.contains("no longer opts in")),
			"got: {error:?}"
		);
	}

	#[test]
	fn an_explicit_token_needs_an_enveloped_record() {
		let item = item_struct("State");
		let mut manifest = manifest_for(&item, ContractKind::Instruction, MigrationAuto::all());
		for history in manifest.contracts.values_mut() {
			history.envelope = false;
		}
		let error = resolve_expansion(
			&item,
			ContractKind::Instruction,
			LayoutKind::Fixed,
			Some(true),
			Some(&manifest),
			Path::new("program-root"),
			"",
		)
		.err()
		.map(|error| error.to_string());
		assert!(
			error
				.as_deref()
				.is_some_and(|error| error.contains("without a version envelope")),
			"got: {error:?}"
		);
	}

	/// An enveloped instruction built from one `schema` per version, as the
	/// validated manifest records it: every later version has a transition.
	fn instruction_expansion(schemas: Vec<DataSchema>) -> MigrationExpansion {
		let identity = ContractIdentity::try_new(ContractKind::Instruction, 1, 2);
		let identity = identity.unwrap_or_else(|error| panic!("identity: {error}"));
		let process = pina_abi::ProcessContract {
			accounts: Vec::new(),
		};
		let versions = schemas
			.into_iter()
			.enumerate()
			.map(|(number, schema)| {
				SchemaVersion {
					schema,
					process: Some(process.clone()),
					transition: (number > 0).then(|| {
						Transition {
							mode: TransitionMode::Manual,
							renames: Vec::new(),
							implementation_sha256: None,
						}
					}),
				}
			})
			.collect::<Vec<_>>();
		MigrationExpansion {
			current_version: u32::try_from(versions.len().saturating_sub(1)).unwrap_or(u32::MAX),
			version_type: MigrationVersionType::U8,
			discriminator_bytes: 1,
			discriminator_value: 2,
			history: ContractHistory {
				identity,
				rust_name: "UpdateInstruction".to_owned(),
				envelope: true,
				versions,
			},
			defined_types: BTreeMap::new(),
			manifest_prefix: String::new(),
		}
	}

	fn expand_instruction(expansion: &MigrationExpansion) -> syn::Result<proc_macro2::TokenStream> {
		let crate_path: syn::Path = syn::parse_quote!(::pina);
		let struct_name = syn::Ident::new("UpdateInstruction", proc_macro2::Span::call_site());
		expansion.instruction_implementation(&crate_path, &struct_name)
	}

	/// An enveloped instruction expands the normalizer the generated entrypoint
	/// calls, which converts a historical payload before handing the current
	/// bytes and the client's version to `process_from_version`.
	#[test]
	fn an_enveloped_instruction_normalizes_before_processing() {
		let old = test_schema(&item_struct("Old"));
		let current = test_schema(&item_struct("UpdateInstruction"));
		let expansion = instruction_expansion(vec![old.clone(), current]);
		let tokens = expand_instruction(&expansion);
		let tokens = tokens.unwrap_or_else(|error| panic!("expand: {error}"));
		let tokens = tokens.to_string();

		for expected in [
			"pub fn with_current_instruction_data",
			"__with_current_instruction_data",
			"pub fn process_versioned",
			"process_from_version",
			"fn migrate_stale_instruction",
			"fn validate_current_instruction",
			"mod v0_to_v1",
			"migrations/transitions/instruction_1_02/v0_to_v1.rs",
		] {
			assert!(
				tokens.contains(expected),
				"missing `{expected}` in {tokens}"
			);
		}
		assert!(
			!tokens.contains(". fill (0)"),
			"equal-size migration should not zero trailing workspace bytes: {tokens}"
		);

		let wider: ItemStruct = syn::parse_quote! {
			struct UpdateInstruction {
				pub value: u64,
				pub extra: u64,
			}
		};
		let growing = instruction_expansion(vec![old, test_schema(&wider)]);
		let growing_tokens = expand_instruction(&growing)
			.expect("expand growing instruction")
			.to_string();
		assert!(
			growing_tokens.contains(". fill (0)"),
			"growing instruction migration must zero trailing workspace bytes: {growing_tokens}"
		);
	}

	#[test]
	fn instruction_histories_must_be_fixed_and_sized() {
		let compact = DataSchema {
			layout: LayoutKind::Compact,
			fields: Vec::new(),
		};
		let error = expand_instruction(&instruction_expansion(vec![compact])).err();
		let error = error.map(|error| error.to_string());
		assert!(
			error
				.as_deref()
				.is_some_and(|error| error.contains("must use fixed layouts")),
			"got: {error:?}"
		);

		let unsized_field = DataSchema {
			layout: LayoutKind::Fixed,
			fields: vec![pina_abi::FieldSchema {
				name: "value".to_owned(),
				rust_type: "Unknown".to_owned(),
			}],
		};
		let error = expand_instruction(&instruction_expansion(vec![unsized_field])).err();
		let error = error.map(|error| error.to_string());
		assert!(
			error
				.as_deref()
				.is_some_and(|error| error.contains("size overflowed")),
			"got: {error:?}"
		);

		let error = expand_instruction(&instruction_expansion(Vec::new())).err();
		let error = error.map(|error| error.to_string());
		assert!(
			error
				.as_deref()
				.is_some_and(|error| error.contains("history is empty")),
			"got: {error:?}"
		);
	}

	/// An event is versioned, not migrated: its later versions carry no
	/// transitions, so expanding it reads no transition files.
	#[test]
	fn a_multi_version_event_expands_without_transition_files() {
		let item = item_struct("Changed");
		let schema = test_schema(&item);
		let identity = ContractIdentity::try_new(ContractKind::Event, 1, 4);
		let identity = identity.unwrap_or_else(|error| panic!("identity: {error}"));
		let mut manifest = MigrationManifest::new("program".to_owned(), MigrationVersionType::U8);
		manifest.contracts.insert(
			identity.key(),
			ContractHistory {
				identity,
				rust_name: "Changed".to_owned(),
				envelope: true,
				versions: vec![
					SchemaVersion {
						schema: test_schema(&item_struct("Old")),
						process: None,
						transition: None,
					},
					SchemaVersion {
						schema,
						process: None,
						transition: None,
					},
				],
			},
		);
		let expansion = resolve_expansion(
			&item,
			ContractKind::Event,
			LayoutKind::Fixed,
			Some(true),
			Some(&manifest),
			Path::new("program-root-without-transitions"),
			"",
		);
		let expansion = expansion.unwrap_or_else(|error| panic!("event expansion: {error}"));
		let expansion = expansion.unwrap_or_else(|| panic!("an enveloped event expands"));
		assert_eq!(expansion.current_version, 1);
	}

	fn write_manifest(program_dir: &Path, source: &[u8]) -> PathBuf {
		let path = program_dir.join(MANIFEST_PATH);
		let parent = path
			.parent()
			.unwrap_or_else(|| panic!("manifest path has a parent directory"));
		std::fs::create_dir_all(parent)
			.unwrap_or_else(|error| panic!("create manifest directory: {error}"));
		std::fs::write(&path, source).unwrap_or_else(|error| panic!("write manifest: {error}"));
		path
	}

	fn encode(manifest: &MigrationManifest) -> Vec<u8> {
		pina_abi::encode_manifest(manifest)
			.unwrap_or_else(|error| panic!("encode manifest: {error}"))
	}

	#[test]
	fn derived_ladder_keeps_account_contracts_in_identity_order() {
		let temp = tempfile::tempdir().unwrap_or_else(|error| panic!("temp dir: {error}"));
		let root = std::fs::canonicalize(temp.path())
			.unwrap_or_else(|error| panic!("canonical temp: {error}"));

		// Two accounts plus an event: only accounts become slots, and manifest
		// key order (`account:1:01` < `account:1:02`) decides their order,
		// matching the order generated clients compose.
		let mut manifest = MigrationManifest::new("program".to_owned(), MigrationVersionType::U8);
		for (name, kind, value) in [
			("Zebra", ContractKind::Account, 1u64),
			("Alpha", ContractKind::Account, 2u64),
			("Runner", ContractKind::Event, 3u64),
		] {
			let item = item_struct(name);
			let schema = pina_abi::data_schema(&item, LayoutKind::Fixed)
				.unwrap_or_else(|error| panic!("schema: {error}"));
			let identity = ContractIdentity::try_new(kind, 1, value)
				.unwrap_or_else(|error| panic!("identity: {error}"));
			manifest.contracts.insert(
				identity.key(),
				ContractHistory {
					identity,
					rust_name: name.to_owned(),
					envelope: true,
					versions: vec![SchemaVersion {
						schema,
						process: None,
						transition: None,
					}],
				},
			);
		}
		let path = write_manifest(&root, &encode(&manifest));
		let enum_name = syn::Ident::new("Instruction", proc_macro2::Span::call_site());
		let (ladder, all_v0) = manifest_account_ladder_at(&enum_name, &path)
			.unwrap_or_else(|error| panic!("derive ladder: {error}"));

		let names: Vec<String> = ladder.iter().map(ToString::to_string).collect();
		assert_eq!(names, vec!["Zebra".to_owned(), "Alpha".to_owned()]);
		assert!(all_v0);
	}

	#[test]
	fn absent_manifest_derives_an_empty_ladder() {
		let temp = tempfile::tempdir().unwrap_or_else(|error| panic!("temp dir: {error}"));
		let root = std::fs::canonicalize(temp.path())
			.unwrap_or_else(|error| panic!("canonical temp: {error}"));
		let enum_name = syn::Ident::new("Instruction", proc_macro2::Span::call_site());
		let path = root.join(MANIFEST_PATH);
		let (ladder, all_v0) = manifest_account_ladder_at(&enum_name, &path)
			.unwrap_or_else(|error| panic!("derive ladder: {error}"));

		assert!(ladder.is_empty());
		assert!(all_v0);
	}

	#[test]
	fn read_manifest_reports_the_absent_program_manifest() {
		let item = item_struct("State");
		let (manifest, _program_dir, _prefix) =
			read_manifest(&item).unwrap_or_else(|error| panic!("read absent manifest: {error}"));

		assert!(manifest.is_none());
	}

	#[test]
	fn read_manifest_at_round_trips_the_recorded_auto_policy() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let item = item_struct("State");
		let mut manifest = manifest_for(&item, ContractKind::Account, MigrationAuto::all());
		manifest.auto.add(ContractKind::Event);
		write_manifest(temp.path(), &encode(&manifest));

		let loaded = read_manifest_at(&item, temp.path())
			.unwrap_or_else(|error| panic!("read manifest: {error}"))
			.expect("a written manifest must be read");

		assert_eq!(loaded.auto, manifest.auto);
		assert_eq!(loaded.contracts.len(), 1);
	}

	#[test]
	fn read_manifest_at_rejects_invalid_and_inconsistent_documents() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let item = item_struct("State");
		assert!(
			read_manifest_at(&item, temp.path())
				.unwrap_or_else(|error| panic!("read absent manifest: {error}"))
				.is_none()
		);

		// A future document version is rejected before the typed model is read.
		write_manifest(temp.path(), br#"{"abiVersion":"99.0"}"#);
		let future = read_manifest_at(&item, temp.path()).expect_err("future formats must fail");
		assert!(
			future.to_string().contains("invalid migration manifest"),
			"unexpected message: {future}"
		);

		// A document whose contract key disagrees with its identity fails
		// validation after a successful parse.
		let mut value: serde_json::Value = serde_json::from_slice(&encode(&manifest_for(
			&item,
			ContractKind::Account,
			MigrationAuto::all(),
		)))
		.unwrap_or_else(|error| panic!("manifest json: {error}"));
		let contracts = value["contracts"]
			.as_object_mut()
			.unwrap_or_else(|| panic!("manifest contracts object"));
		let history = contracts
			.iter()
			.next()
			.map(|(key, history)| (key.clone(), history.clone()))
			.unwrap_or_else(|| panic!("one recorded contract"));
		contracts.remove(&history.0);
		contracts.insert("account:9:09".to_owned(), history.1);
		write_manifest(
			temp.path(),
			&serde_json::to_vec(&value).unwrap_or_else(|error| panic!("encode json: {error}")),
		);

		let inconsistent =
			read_manifest_at(&item, temp.path()).expect_err("mismatched keys must fail");
		assert!(
			inconsistent
				.to_string()
				.contains("invalid migration manifest"),
			"unexpected message: {inconsistent}"
		);
	}

	#[test]
	fn read_manifest_at_reports_unreadable_manifest_paths() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let item = item_struct("State");

		// A directory at the manifest path fails every read except `NotFound`,
		// so the resolution failure is reported instead of a silent "no
		// policy". The message must not claim that `State` opted into anything.
		let path = temp.path().join(MANIFEST_PATH);
		std::fs::create_dir_all(&path)
			.unwrap_or_else(|error| panic!("create manifest directory: {error}"));

		let error =
			read_manifest_at(&item, temp.path()).expect_err("a directory cannot be a manifest");
		let message = error.to_string();
		assert!(
			message.contains("cannot resolve its migration policy"),
			"message: {message}"
		);
		assert!(message.contains("could not be read"), "message: {message}");
		assert!(
			message.contains("pina migrations create"),
			"message: {message}"
		);
		assert!(
			message.contains(&path.display().to_string()),
			"message: {message}"
		);
		assert!(!message.contains("is opted into migrations"));
	}

	#[test]
	fn read_manifest_at_rejects_manifests_that_are_not_utf8_documents() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let item = item_struct("State");

		// `read_manifest_at` never decodes UTF-8 itself, so garbage bytes fail
		// inside `decode_manifest` and are reported as an invalid document.
		let path = write_manifest(temp.path(), &[0xFF, 0xFE, b'{', b'}']);
		let garbage =
			read_manifest_at(&item, temp.path()).expect_err("invalid UTF-8 cannot be a manifest");
		let message = garbage.to_string();
		assert!(
			message.contains("invalid migration manifest"),
			"message: {message}"
		);
		assert!(
			message.contains(&path.display().to_string()),
			"message: {message}"
		);
	}

	#[test]
	fn enabled_declarations_require_the_manifest_file() {
		let item = item_struct("State");
		let program_dir = std::path::Path::new("program-root");
		let resolve = |declared, manifest| {
			resolve_expansion(
				&item,
				ContractKind::Account,
				LayoutKind::Fixed,
				declared,
				manifest,
				program_dir,
				"",
			)
		};

		// An unannotated declaration without a manifest has no policy to resolve.
		assert!(
			resolve(None, None)
				.unwrap_or_else(|error| panic!("absent manifest: {error}"))
				.is_none()
		);

		// An explicit token still names the missing file and the remedy.
		let error = resolve(Some(true), None).err();
		let error = error.unwrap_or_else(|| panic!("an enabled declaration requires a manifest"));
		let message = error.to_string();
		assert!(message.contains("does not exist"), "message: {message}");
		assert!(
			message.contains("pina migrations create"),
			"message: {message}"
		);
		assert!(
			message.contains(&program_dir.join(MANIFEST_PATH).display().to_string()),
			"message: {message}"
		);

		// With a manifest, an auto-covered declaration expands against it.
		let manifest = manifest_for(&item, ContractKind::Account, MigrationAuto::all());
		let expansion = resolve(None, Some(&manifest));
		let expansion = expansion.unwrap_or_else(|error| panic!("auto manifest: {error}"));
		assert!(expansion.is_some());
	}

	fn ladder_path(name: &str) -> syn::Path {
		syn::parse_str(name).unwrap_or_else(|error| panic!("test path: {error}"))
	}

	#[test]
	fn ladder_without_a_cargo_manifest_dir_is_rejected() {
		let error = verify_ladder(
			&syn::parse_str::<syn::Ident>("Instruction")
				.unwrap_or_else(|error| panic!("ident: {error}")),
			&[ladder_path("State")],
			None,
		)
		.unwrap_err();

		assert!(
			error
				.to_string()
				.contains("could not locate Cargo manifest")
		);
	}

	#[test]
	fn ladder_without_a_manifest_names_the_remedy() {
		let dir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
		let error = verify_ladder(
			&syn::parse_str::<syn::Ident>("Instruction")
				.unwrap_or_else(|error| panic!("ident: {error}")),
			&[ladder_path("State")],
			Some(dir.path()),
		)
		.unwrap_err();

		let message = error.to_string();
		assert!(message.contains("does not exist"), "message: {message}");
		assert!(
			message.contains("pina migrations create"),
			"message: {message}"
		);
		// The diagnostic must not embed the resolved path: it contains the cargo
		// target directory, which differs between build environments.
		assert!(!message.contains(dir.path().to_str().unwrap_or_default()));
	}

	#[test]
	fn unreadable_manifest_is_reported() {
		let dir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
		let migrations = dir.path().join("migrations");
		std::fs::create_dir_all(&migrations)
			.unwrap_or_else(|error| panic!("test migrations dir: {error}"));
		// A directory in place of the manifest makes the read fail with a
		// non-NotFound error on every supported platform.
		std::fs::create_dir_all(migrations.join("manifest.json"))
			.unwrap_or_else(|error| panic!("test manifest dir: {error}"));

		let error = verify_ladder(
			&syn::parse_str::<syn::Ident>("Instruction")
				.unwrap_or_else(|error| panic!("ident: {error}")),
			&[ladder_path("State")],
			Some(dir.path()),
		)
		.unwrap_err();

		let message = error.to_string();
		assert!(message.contains("could not be read"), "message: {message}");
	}

	#[test]
	fn malformed_manifest_is_reported() {
		let dir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
		write_manifest(dir.path(), b"not json");

		let error = verify_ladder(
			&syn::parse_str::<syn::Ident>("Instruction")
				.unwrap_or_else(|error| panic!("ident: {error}")),
			&[ladder_path("State")],
			Some(dir.path()),
		)
		.unwrap_err();

		assert!(error.to_string().contains("invalid migration manifest"));
	}

	#[test]
	fn manifest_failing_validation_is_reported() {
		let dir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
		// A document version this build cannot read fails validation.
		write_manifest(
			dir.path(),
			br#"{"abiVersion":"99.0","programId":"GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS","versionType":"u8","contracts":{}}"#,
		);

		let error = verify_ladder(
			&syn::parse_str::<syn::Ident>("Instruction")
				.unwrap_or_else(|error| panic!("ident: {error}")),
			&[ladder_path("State")],
			Some(dir.path()),
		)
		.unwrap_err();

		assert!(error.to_string().contains("invalid migration manifest"));
	}

	#[test]
	fn ladder_entry_missing_from_the_manifest_is_reported() {
		let dir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
		let item = item_struct("State");
		let manifest = manifest_for(&item, ContractKind::Account, MigrationAuto::none());
		write_manifest(dir.path(), &encode(&manifest));

		let error = verify_ladder(
			&syn::parse_str::<syn::Ident>("Instruction")
				.unwrap_or_else(|error| panic!("ident: {error}")),
			&[ladder_path("Unrelated")],
			Some(dir.path()),
		)
		.unwrap_err();

		let message = error.to_string();
		assert!(message.contains("Unrelated"), "message: {message}");
	}

	#[test]
	fn ladder_fully_recorded_in_the_manifest_passes() {
		let dir = TempDir::new().expect("tempdir");
		let item = item_struct("State");
		let manifest = manifest_for(&item, ContractKind::Account, MigrationAuto::none());
		write_manifest(dir.path(), &encode(&manifest));

		let enum_ident = syn::parse_str::<syn::Ident>("Instruction").expect("ident");
		let all_v0 = verify_ladder(&enum_ident, &[ladder_path("State")], Some(dir.path()))
			.expect("recorded contract");
		assert!(all_v0);

		// A multi-version contract (current_version >= 1) sets `all_v0 = false`
		// in both `manifest_account_ladder_at` and `verify_ladder`.
		let multi_dir = TempDir::new().expect("tempdir");
		let multi_history = ContractHistory {
			rust_name: "State".to_owned(),
			..gate_contract(ContractKind::Account, 1, 2)
		};
		let path = write_gate_manifest(multi_dir.path(), &[multi_history]);
		let (_ladder, derived_all_v0) =
			manifest_account_ladder_at(&enum_ident, &path).expect("multi-version ladder");
		assert!(!derived_all_v0);
		let explicit_all_v0 =
			verify_ladder(&enum_ident, &[ladder_path("State")], Some(multi_dir.path()))
				.expect("multi-version explicit ladder");
		assert!(!explicit_all_v0);
	}

	#[test]
	fn render_abi_type_preserves_module_paths_for_user_types() {
		let crate_path: syn::Path = syn::parse_quote!(::pina);
		let span: syn::Ident = syn::parse_quote!(State);

		let qualified = abi_type_tokens("types::Status", &crate_path, &span)
			.expect("module-qualified type")
			.to_string();
		assert_eq!(qualified, "types :: Status");

		let rooted = abi_type_tokens("::ext::types::Status", &crate_path, &span)
			.expect("root-qualified type")
			.to_string();
		assert_eq!(rooted, ":: ext :: types :: Status");

		let builtin = abi_type_tokens("pina::Address", &crate_path, &span)
			.expect("builtin Address")
			.to_string();
		assert_eq!(builtin, ":: pina :: Address");
	}

	#[test]
	fn verify_transition_files_accepts_crlf_matching_lf_hash() {
		let dir = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
		let item = item_struct("State");
		let mut manifest = manifest_for(&item, ContractKind::Account, MigrationAuto::none());
		let history = manifest
			.contracts
			.values_mut()
			.next()
			.expect("single contract");
		let lf_source = "pub(crate) fn migrate(data: &mut [u8]) {\n\tlet _ = data;\n}\n";
		let crlf_source = lf_source.replace('\n', "\r\n");
		let v1_schema = pina_abi::DataSchema::try_new(
			LayoutKind::Fixed,
			vec![
				pina_abi::FieldSchema {
					name: "value".to_owned(),
					rust_type: "u64".to_owned(),
				},
				pina_abi::FieldSchema {
					name: "extra".to_owned(),
					rust_type: "u8".to_owned(),
				},
			],
		)
		.expect("v1 schema");
		history.versions.push(pina_abi::SchemaVersion {
			schema: v1_schema,
			process: None,
			transition: Some(pina_abi::Transition {
				mode: TransitionMode::Manual,
				renames: Vec::new(),
				implementation_sha256: Some(pina_abi::sha256_bytes(lf_source.as_bytes())),
			}),
		});
		let rel = pina_abi::transition_path(&history.identity, 0, 1);
		let full = dir.path().join(rel);
		std::fs::create_dir_all(full.parent().expect("parent")).expect("mkdir");
		std::fs::write(&full, crlf_source.as_bytes()).expect("write crlf transition");

		verify_transition_files(&item, dir.path(), history)
			.expect("CRLF transition must verify against LF hash");
	}

	fn schema_of(layout: LayoutKind, fields: &[(&str, &str)]) -> pina_abi::DataSchema {
		pina_abi::DataSchema::try_new(
			layout,
			fields
				.iter()
				.map(|(name, rust_type)| {
					pina_abi::FieldSchema {
						name: (*name).to_owned(),
						rust_type: (*rust_type).to_owned(),
					}
				})
				.collect(),
		)
		.expect("valid test schema")
	}

	fn manual_version(schema: pina_abi::DataSchema) -> pina_abi::SchemaVersion {
		pina_abi::SchemaVersion {
			schema,
			process: None,
			transition: Some(pina_abi::Transition {
				mode: TransitionMode::Manual,
				renames: Vec::new(),
				implementation_sha256: Some(pina_abi::sha256_bytes(b"stub")),
			}),
		}
	}

	fn automatic_version(schema: pina_abi::DataSchema) -> pina_abi::SchemaVersion {
		pina_abi::SchemaVersion {
			schema,
			process: None,
			transition: Some(pina_abi::Transition {
				mode: TransitionMode::Automatic,
				renames: Vec::new(),
				implementation_sha256: None,
			}),
		}
	}

	fn make_expansion(
		kind: ContractKind,
		rust_name: &str,
		versions: Vec<pina_abi::SchemaVersion>,
	) -> MigrationExpansion {
		let identity = pina_abi::ContractIdentity::try_new(kind, 1, 1).expect("valid identity");
		let current_version = u32::try_from(versions.len().saturating_sub(1)).expect("version");
		let history = pina_abi::ContractHistory {
			identity,
			rust_name: rust_name.to_owned(),
			envelope: true,
			versions,
		};
		MigrationExpansion {
			current_version,
			version_type: pina_abi::MigrationVersionType::U8,
			discriminator_bytes: 1,
			discriminator_value: 1,
			history,
			defined_types: BTreeMap::new(),
			manifest_prefix: String::new(),
		}
	}

	#[test]
	fn typed_manual_transitions_cover_all_layouts_and_oversized_raw_fallback() {
		let squeeze = |tokens: proc_macro2::TokenStream| -> String {
			tokens
				.to_string()
				.chars()
				.filter(|ch| !ch.is_whitespace())
				.collect()
		};
		let crate_path: syn::Path = syn::parse_quote!(::pina);
		let vis: syn::Visibility = syn::parse_quote!(pub);
		let name: syn::Ident = syn::parse_quote!(State);

		// 1. Instruction manual transitions (`v0 -> v1 -> v2`) use typed `From`/`To`
		//    + `initialize` with exact source/destination sizes & types for each step.
		let ix_expansion = make_expansion(
			ContractKind::Instruction,
			"UpdateIx",
			vec![
				pina_abi::SchemaVersion {
					schema: schema_of(LayoutKind::Fixed, &[("value", "u64")]),
					process: None,
					transition: None,
				},
				manual_version(schema_of(
					LayoutKind::Fixed,
					&[("value", "u64"), ("memo", "u16")],
				)),
				manual_version(schema_of(
					LayoutKind::Fixed,
					&[("value", "u64"), ("memo", "u32")],
				)),
			],
		);
		let ix_tokens = squeeze(
			ix_expansion
				.instruction_implementation(&crate_path, &syn::parse_quote!(UpdateIx))
				.expect("instruction expansion"),
		);
		assert!(ix_tokens.contains("pub(crate)typeFrom="));
		assert!(ix_tokens.contains("letmut__pina_src=[0_u8;10usize];"));
		assert!(ix_tokens.contains("letmut__pina_src=[0_u8;12usize];"));
		assert!(ix_tokens.contains(
			"<__PinaMigrationUpdateIxV0as::pina::PinaPodFixed>::read_exact(&__pina_src)"
		));
		assert!(ix_tokens.contains(
			"<__PinaMigrationUpdateIxV1as::pina::PinaPodFixed>::read_exact(&__pina_src)"
		));
		assert!(ix_tokens.contains(
			"<__PinaMigrationUpdateIxV1as::pina::PinaPodFixed>::initialize(&mutworkspace[..12usize]"
		));
		assert!(
			ix_tokens
				.contains("<UpdateIxas::pina::PinaPodFixed>::initialize(&mutworkspace[..14usize]")
		);
		assert!(ix_tokens.contains(
			"<__PinaMigrationUpdateIxV1as::pina::PinaPodFixed>::validate_exact(&workspace[..12usize]"
		));
		assert!(
			ix_tokens
				.contains("<UpdateIxas::pina::PinaPodFixed>::validate_exact(&workspace[..14usize]")
		);
		assert!(!ix_tokens.contains("__PinaMigrationUpdateIxV2"));

		// 2. Fixed -> Fixed -> Fixed account (`<= MAX_MIGRATION_WORKSPACE`) uses typed handles
		//    with exact aliases and sizes for both intermediate and final destinations.
		let fixed_typed = make_expansion(
			ContractKind::Account,
			"State",
			vec![
				pina_abi::SchemaVersion {
					schema: schema_of(LayoutKind::Fixed, &[("amount", "u8")]),
					process: None,
					transition: None,
				},
				manual_version(schema_of(LayoutKind::Fixed, &[("amount", "u16")])),
				manual_version(schema_of(LayoutKind::Fixed, &[("amount", "u32")])),
			],
		);
		let fixed_typed_tokens = squeeze(
			fixed_typed
				.account_implementation(&crate_path, &name, &vis)
				.expect("fixed typed expansion")
				.expect("fixed typed tokens"),
		);
		assert!(fixed_typed_tokens.contains(
			"pub(crate)modv0_to_v1{pub(crate)typeFrom=<super::super::__PinaMigrationStateV0as::pina::PinaPodFixed>::Zc;pub(crate)typeTo=<super::super::__PinaMigrationStateV1as::pina::PinaPodFixed>::Zc;"
		));
		assert!(fixed_typed_tokens.contains(
			"pub(crate)modv1_to_v2{pub(crate)typeFrom=<super::super::__PinaMigrationStateV1as::pina::PinaPodFixed>::Zc;pub(crate)typeTo=<super::super::Stateas::pina::PinaPodFixed>::Zc;"
		));
		assert!(fixed_typed_tokens.contains("destination.get_mut(..4usize)"));
		assert!(fixed_typed_tokens.contains("destination.get_mut(..6usize)"));
		assert!(
			fixed_typed_tokens
				.contains("<__PinaMigrationStateV1as::pina::PinaPodFixed>::initialize")
		);
		assert!(fixed_typed_tokens.contains("<Stateas::pina::PinaPodFixed>::initialize"));
		assert!(
			!fixed_typed_tokens
				.contains("<__PinaMigrationStateV0as::pina::PinaPodFixed>::initialize")
		);
		assert!(!fixed_typed_tokens.contains("__PinaMigrationStateV2"));

		// 3. Fixed -> Fixed account (`> MAX_MIGRATION_WORKSPACE`) falls back to raw bytes.
		let fixed_oversized = make_expansion(
			ContractKind::Account,
			"State",
			vec![
				pina_abi::SchemaVersion {
					schema: schema_of(LayoutKind::Fixed, &[("blob", "[u8; 1024]")]),
					process: None,
					transition: None,
				},
				manual_version(schema_of(LayoutKind::Fixed, &[("blob", "[u8; 1025]")])),
			],
		);
		let fixed_oversized_tokens = squeeze(
			fixed_oversized
				.account_implementation(&crate_path, &name, &vis)
				.expect("fixed oversized expansion")
				.expect("fixed oversized tokens"),
		);
		assert!(!fixed_oversized_tokens.contains("pub(crate)typeFrom="));
		assert!(fixed_oversized_tokens.contains("v0_to_v1::migrate(destination)"));

		// 4. Variable-history account covering all 4 typed layout pairs
		//    (Fixed->Fixed, Fixed->Compact, Compact->Compact, Compact->Fixed),
		//    synthesized automatic step, oversized raw Fixed->Fixed, and historical compact `projected_bytes`.
		let mixed = make_expansion(
			ContractKind::Account,
			"State",
			vec![
				pina_abi::SchemaVersion {
					schema: schema_of(LayoutKind::Fixed, &[("amount", "u8")]),
					process: None,
					transition: None,
				},
				manual_version(schema_of(LayoutKind::Fixed, &[("amount", "u16")])),
				manual_version(schema_of(LayoutKind::Compact, &[("name", "String<5>")])),
				manual_version(schema_of(
					LayoutKind::Compact,
					&[("name", "String<5>"), ("tags", "Vec<u16, 2>")],
				)),
				manual_version(schema_of(LayoutKind::Fixed, &[("blob", "[u8; 1024]")])),
				manual_version(schema_of(LayoutKind::Fixed, &[("blob", "[u8; 1025]")])),
				automatic_version(schema_of(
					LayoutKind::Fixed,
					&[("blob", "[u8; 1025]"), ("tail", "u8")],
				)),
			],
		);
		let mixed_tokens = squeeze(
			mixed
				.account_implementation(&crate_path, &name, &vis)
				.expect("mixed compact/fixed expansion")
				.expect("mixed tokens"),
		);
		assert!(mixed_tokens.contains("letmut__pina_src=[0_u8;3usize];"));
		assert!(mixed_tokens.contains("letmut__pina_src=[0_u8;4usize];"));
		assert!(mixed_tokens.contains("CompactMigrationWriter"));
		assert!(mixed_tokens.contains("pub(crate)typeFrom<'a>="));
		assert!(mixed_tokens.contains("pub(crate)typeToPatch<'a>="));
		assert!(mixed_tokens.contains("pubfnprojected_bytes"));
		assert!(mixed_tokens.contains("skip_accessor,skip_patch"));
		assert!(mixed_tokens.contains("typePlan=(u32,usize,usize)"));
		assert!(mixed_tokens.contains("lettarget_size=1027usize;"));
		assert!(mixed_tokens.contains("v4_to_v5::migrate(destination)"));
		assert!(
			!mixed_tokens.contains("v5_to_v6"),
			"automatic transition v5->v6 must be synthesized inline without a file module"
		);
		assert!(mixed_tokens.contains("destination.get_mut(1027usize)"));
		assert!(mixed_tokens.contains("*__pina_byte=0;"));
		assert!(!mixed_tokens.contains("v0_to_v1::migrate(destination)"));
		assert!(!mixed_tokens.contains("v4_to_v5::target_size"));

		// 5. Compact -> Compact with optional tail omits `projected_bytes`, and oversized
		//    raw transitions (`Compact->Compact`, `Compact->Fixed`, `Fixed->Compact`)
		//    all use raw `target_size(data)` / `working_size` while `Fixed->Fixed` uses
		//    compile-time fixed sizes.
		let oversized_compact = make_expansion(
			ContractKind::Account,
			"State",
			vec![
				pina_abi::SchemaVersion {
					schema: schema_of(
						LayoutKind::Compact,
						&[("blob", "[u8; 1024]"), ("note", "Option<String<4>>")],
					),
					process: None,
					transition: None,
				},
				manual_version(schema_of(
					LayoutKind::Compact,
					&[("blob", "[u8; 1024]"), ("name", "String<4>")],
				)),
				manual_version(schema_of(LayoutKind::Fixed, &[("blob", "[u8; 1024]")])),
				manual_version(schema_of(
					LayoutKind::Compact,
					&[("blob", "[u8; 1024]"), ("name", "String<4>")],
				)),
			],
		);
		let oversized_compact_tokens = squeeze(
			oversized_compact
				.account_implementation(&crate_path, &name, &vis)
				.expect("oversized compact expansion")
				.expect("oversized compact tokens"),
		);
		assert!(
			!oversized_compact_tokens.contains("impl__PinaMigrationStateV0{pubfnprojected_bytes")
		);
		assert!(
			oversized_compact_tokens.contains("impl__PinaMigrationStateV1{pubfnprojected_bytes")
		);
		assert!(!oversized_compact_tokens.contains("CompactMigrationWriter"));
		assert!(oversized_compact_tokens.contains("v0_to_v1::target_size(data)"));
		assert!(oversized_compact_tokens.contains("v1_to_v2::target_size(data)"));
		assert!(oversized_compact_tokens.contains("v2_to_v3::target_size(data)"));
		assert!(oversized_compact_tokens.contains("v0_to_v1::working_size"));
		assert!(oversized_compact_tokens.contains("v1_to_v2::working_size"));
		assert!(oversized_compact_tokens.contains("v2_to_v3::working_size"));

		// 6. `checked_total_size` surfaces overflow as a spanned `syn::Error`.
		assert_eq!(
			checked_total_size(Some(16), &name, "overflow").ok(),
			Some(16)
		);
		assert!(checked_total_size(None, &name, "overflow").is_err());
	}

	#[test]
	fn synthesized_automatic_transitions_collapse_chains_and_cover_move_ops() {
		let squeeze = |tokens: proc_macro2::TokenStream| -> String {
			tokens
				.to_string()
				.chars()
				.filter(|ch| !ch.is_whitespace())
				.collect()
		};
		let crate_path: syn::Path = syn::parse_quote!(::pina);
		let vis: syn::Visibility = syn::parse_quote!(pub);
		let name: syn::Ident = syn::parse_quote!(State);
		let disc: syn::Path = syn::parse_quote!(Account);
		let variant: syn::Ident = syn::parse_quote!(State);

		// 1. Account with consecutive automatic appends (v0 -> v1 -> v2) collapses
		//    into compact `u8` plan IDs with coalesced zero-fill and zero transition
		//    modules on disk.
		let auto_account = make_expansion(
			ContractKind::Account,
			"State",
			vec![
				SchemaVersion {
					schema: schema_of(LayoutKind::Fixed, &[("value", "u64")]),
					process: None,
					transition: None,
				},
				automatic_version(schema_of(
					LayoutKind::Fixed,
					&[("value", "u64"), ("enabled", "bool")],
				)),
				automatic_version(schema_of(
					LayoutKind::Fixed,
					&[("value", "u64"), ("enabled", "bool"), ("rev", "u8")],
				)),
			],
		);
		let acct_tokens = squeeze(
			auto_account
				.account_implementation(&crate_path, &name, &vis)
				.expect("auto account")
				.expect("auto account tokens"),
		);
		assert!(!acct_tokens.contains("mod__pina_state_account_migrations"));
		assert!(acct_tokens.contains("typePlan=u8;"));
		assert!(acct_tokens.contains("fnplan_migration_bounded"));
		assert!(acct_tokens.contains("0u8=>{"));
		assert!(acct_tokens.contains("1u8=>{"));
		assert!(acct_tokens.contains("2u8=>{"));
		assert!(acct_tokens.contains("get_mut(10usize..12usize)"));
		assert!(acct_tokens.contains("*__pina_arr=[0_u8;2usize];"));
		assert!(acct_tokens.contains("ifu32::from(max_steps)>=2u32"));

		// Single-hop automatic account never emits a `max_steps` branch.
		let single_auto_account = make_expansion(
			ContractKind::Account,
			"State",
			vec![
				SchemaVersion {
					schema: schema_of(LayoutKind::Fixed, &[("value", "u64")]),
					process: None,
					transition: None,
				},
				automatic_version(schema_of(
					LayoutKind::Fixed,
					&[("value", "u64"), ("flag", "u8")],
				)),
			],
		);
		let single_auto_tokens = squeeze(
			single_auto_account
				.account_implementation(&crate_path, &name, &vis)
				.expect("single auto account")
				.expect("single auto tokens"),
		);
		assert!(!single_auto_tokens.contains("ifu32::from(max_steps)"));

		// Mixed manual v0->v1 followed by collapsible automatic v1->v2->v3 verifies
		// non-zero `full_to - number_u32 == 2` and monotonic plan ID increments after manual.
		let mixed_account = make_expansion(
			ContractKind::Account,
			"State",
			vec![
				SchemaVersion {
					schema: schema_of(LayoutKind::Fixed, &[("raw", "u32")]),
					process: None,
					transition: None,
				},
				manual_version(schema_of(LayoutKind::Fixed, &[("value", "u64")])),
				automatic_version(schema_of(
					LayoutKind::Fixed,
					&[("value", "u64"), ("a", "u8")],
				)),
				automatic_version(schema_of(
					LayoutKind::Fixed,
					&[("value", "u64"), ("a", "u8"), ("b", "u8")],
				)),
			],
		);
		let mixed_tokens = squeeze(
			mixed_account
				.account_implementation(&crate_path, &name, &vis)
				.expect("mixed account")
				.expect("mixed tokens"),
		);
		assert!(mixed_tokens.contains("0u8=>{"));
		assert!(mixed_tokens.contains("1u8=>{"));
		assert!(mixed_tokens.contains("2u8=>{"));
		assert!(mixed_tokens.contains("3u8=>{"));
		assert!(mixed_tokens.contains("ifu32::from(max_steps)>=2u32"));

		// Verify `MigrationExpansion::implementation` emits ABI_VERSION, SCHEMA_SHA256,
		// and compile-time size assertion.
		let impl_tokens = squeeze(auto_account.implementation(&crate_path, &name, &disc, &variant));
		assert!(impl_tokens.contains("pubconstABI_VERSION:u32=2u32;"));
		assert!(impl_tokens.contains("pubconstSCHEMA_SHA256:&'staticstr="));
		assert!(impl_tokens.contains("size_of::<<Stateas::pina::PinaPodFixed>::Zc>()==12usize"));

		// 1b. Cover non-power-of-two single zero (`len = 3`), multi-op `Zero` lengths
		//     (`len = 2` and `len = 3`), multi-op `temp_bytes == 0` shift, and pure
		//     tail-zero elision on instructions.
		let wide_zero_account = make_expansion(
			ContractKind::Account,
			"State",
			vec![
				SchemaVersion {
					schema: schema_of(LayoutKind::Fixed, &[("a", "u32"), ("b", "u32")]),
					process: None,
					transition: None,
				},
				automatic_version(schema_of(
					LayoutKind::Fixed,
					&[("a", "u32"), ("b", "u32"), ("pad", "[u8; 3]")],
				)),
				automatic_version(schema_of(
					LayoutKind::Fixed,
					&[
						("b", "u32"),
						("a", "u32"),
						("x", "u16"),
						("pad", "[u8; 3]"),
						("y", "[u8; 3]"),
					],
				)),
			],
		);
		let wide_tokens = squeeze(
			wide_zero_account
				.account_implementation(&crate_path, &name, &vis)
				.expect("wide zero account")
				.expect("wide zero tokens"),
		);
		assert!(wide_tokens.contains("get_mut(10usize..13usize)"));
		assert!(wide_tokens.contains("get_mut(2usize..18usize)"));
		assert!(wide_tokens.contains("__pina_slice.fill(0);"));
		assert!(wide_tokens.contains("__pina_payload[8usize]=0;__pina_payload[9usize]=0;"));
		assert!(wide_tokens.contains("__pina_payload[13usize..16usize].fill(0);"));

		let shift_no_temp = make_expansion(
			ContractKind::Account,
			"State",
			vec![
				SchemaVersion {
					schema: schema_of(LayoutKind::Fixed, &[("a", "u32"), ("b", "u32")]),
					process: None,
					transition: None,
				},
				automatic_version(schema_of(
					LayoutKind::Fixed,
					&[("pad", "u32"), ("a", "u32"), ("b", "u32")],
				)),
			],
		);
		let shift_tokens = squeeze(
			shift_no_temp
				.account_implementation(&crate_path, &name, &vis)
				.expect("shift account")
				.expect("shift tokens"),
		);
		assert!(!shift_tokens.contains("__pina_temp"));
		assert!(shift_tokens.contains("__pina_payload.copy_within(4usize..8usize,8usize);"));
		assert!(shift_tokens.contains("__pina_payload.copy_within(0usize..4usize,4usize);"));

		let tail_only_ix = make_expansion(
			ContractKind::Instruction,
			"TailIx",
			vec![
				SchemaVersion {
					schema: schema_of(LayoutKind::Fixed, &[("value", "u64")]),
					process: None,
					transition: None,
				},
				automatic_version(schema_of(
					LayoutKind::Fixed,
					&[("value", "u64"), ("extra", "u32")],
				)),
			],
		);
		let tail_ix_tokens = squeeze(
			tail_only_ix
				.instruction_implementation(&crate_path, &syn::parse_quote!(TailIx))
				.expect("tail-only ix"),
		);
		assert!(
			!tail_ix_tokens.contains("__pina_arr"),
			"pure tail zero-fills in instructions are elided because workspace is zero-initialized"
		);

		// 1c. Cover `u32` plan ID fallback when `versions.len() * 2 > u8::MAX`.
		let mut long_versions = vec![SchemaVersion {
			schema: schema_of(LayoutKind::Fixed, &[("value", "u64")]),
			process: None,
			transition: None,
		}];
		for _ in 0..128 {
			long_versions.push(automatic_version(schema_of(
				LayoutKind::Fixed,
				&[("value", "u64")],
			)));
		}
		let long_account = make_expansion(ContractKind::Account, "State", long_versions);
		let long_tokens = squeeze(
			long_account
				.account_implementation(&crate_path, &name, &vis)
				.expect("long account")
				.expect("long account tokens"),
		);
		assert!(long_tokens.contains("typePlan=u32;"));

		// 2. Instruction with consecutive automatic transitions (append + swap + no-op)
		//    collapses into direct inline moves including temp scratch (`SaveToTemp` /
		//    `RestoreFromTemp`) and `Copy`, with zero transition file modules.
		let auto_ix = make_expansion(
			ContractKind::Instruction,
			"UpdateIx",
			vec![
				SchemaVersion {
					schema: schema_of(LayoutKind::Fixed, &[("a", "u32"), ("b", "u32")]),
					process: None,
					transition: None,
				},
				automatic_version(schema_of(
					LayoutKind::Fixed,
					&[("b", "u32"), ("a", "u32"), ("flag", "u8")],
				)),
				automatic_version(schema_of(
					LayoutKind::Fixed,
					&[("b", "u32"), ("a", "u32"), ("flag", "u8")],
				)),
			],
		);
		let ix_tokens = squeeze(
			auto_ix
				.instruction_implementation(&crate_path, &syn::parse_quote!(UpdateIx))
				.expect("auto instruction"),
		);
		assert!(!ix_tokens.contains("mod__pina_update_ix_instruction_migrations"));
		assert!(ix_tokens.contains("letmut__pina_temp=[0_u8;4usize];"));
		assert!(ix_tokens.contains(
			"__pina_temp[0usize..4usize].copy_from_slice(&__pina_payload[0usize..4usize]);"
		));
		assert!(ix_tokens.contains("__pina_payload.copy_within(4usize..8usize,0usize);"));
		assert!(ix_tokens.contains(
			"__pina_payload[4usize..8usize].copy_from_slice(&__pina_temp[0usize..4usize]);"
		));
		assert!(ix_tokens.contains("__pina_payload[8usize]=0;"));

		// 3. `verify_transition_files` skips `TransitionMode::Automatic` without needing disk files.
		let temp = TempDir::new().expect("tempdir");
		let item = item_struct("State");
		verify_transition_files(&item, temp.path(), &auto_account.history)
			.expect("automatic transitions require no files on disk");

		// 3b. Variable account manual transition module names use `from = to - 1` (`v0_to_v1`).
		let var_manual = make_expansion(
			ContractKind::Account,
			"State",
			vec![
				SchemaVersion {
					schema: schema_of(LayoutKind::Compact, &[("name", "String<4>")]),
					process: None,
					transition: None,
				},
				manual_version(schema_of(LayoutKind::Fixed, &[("value", "u64")])),
			],
		);
		let var_manual_tokens = squeeze(
			var_manual
				.account_implementation(&crate_path, &name, &vis)
				.expect("var manual")
				.expect("var manual tokens"),
		);
		assert!(var_manual_tokens.contains("pub(crate)modv0_to_v1{"));

		// 4. Impossible automatic transitions fail cleanly in instruction, fixed account, and variable account.
		let bad_auto = make_expansion(
			ContractKind::Account,
			"State",
			vec![
				SchemaVersion {
					schema: schema_of(LayoutKind::Fixed, &[("value", "u64")]),
					process: None,
					transition: None,
				},
				automatic_version(schema_of(LayoutKind::Fixed, &[("value", "u32")])),
			],
		);
		assert!(
			bad_auto
				.account_implementation(&crate_path, &name, &vis)
				.is_err()
		);
		assert!(
			bad_auto
				.instruction_implementation(&crate_path, &name)
				.is_err()
		);

		let bad_var_auto = make_expansion(
			ContractKind::Account,
			"State",
			vec![
				SchemaVersion {
					schema: schema_of(LayoutKind::Compact, &[("name", "String<4>")]),
					process: None,
					transition: None,
				},
				manual_version(schema_of(LayoutKind::Fixed, &[("value", "u64")])),
				automatic_version(schema_of(LayoutKind::Fixed, &[("value", "u32")])),
			],
		);
		assert!(
			bad_var_auto
				.account_implementation(&crate_path, &name, &vis)
				.is_err()
		);
	}

	#[test]
	fn snapshot_expansion_layout_proofs_and_manifest_cache_work_end_to_end() {
		let squeeze = |tokens: proc_macro2::TokenStream| -> String {
			tokens
				.to_string()
				.chars()
				.filter(|ch| !ch.is_whitespace())
				.collect()
		};
		let crate_path: syn::Path = syn::parse_quote!(::pina);
		let name: syn::Ident = syn::parse_quote!(UpdateIx);
		let disc: syn::Path = syn::parse_quote!(Instruction);
		let variant: syn::Ident = syn::parse_quote!(Update);

		// 1. `expansion` surfaces an error when explicitly opted in with no manifest,
		//    and `resolve_instruction_expansion` covers None, Snapshot, and Envelope.
		let item = item_struct("UpdateIx");
		assert!(expansion(&item, ContractKind::Account, LayoutKind::Fixed, Some(true)).is_err());
		let none_res =
			resolve_instruction_expansion(&item, LayoutKind::Fixed, None, None, Path::new("."), "")
				.expect("none");
		let extract_snapshot = |res: InstructionMigration| {
			match res {
				InstructionMigration::Snapshot(snap) => Some(snap),
				InstructionMigration::None | InstructionMigration::Envelope(_) => None,
			}
		};
		assert!(extract_snapshot(none_res).is_none());

		let mut snap_manifest =
			manifest_for(&item, ContractKind::Instruction, MigrationAuto::all());
		for history in snap_manifest.contracts.values_mut() {
			history.envelope = false;
		}
		let snap = extract_snapshot(
			resolve_instruction_expansion(
				&item,
				LayoutKind::Fixed,
				None,
				Some(&snap_manifest),
				Path::new("."),
				"../",
			)
			.expect("snapshot"),
		)
		.expect("snapshot variant");
		let snap_tokens = squeeze(snap.implementation(&crate_path, &name, &disc, &variant));
		assert!(snap_tokens.contains("/../migrations/manifest.json"));
		assert!(snap_tokens.contains("pubconstABI_VERSION:u32=0;"));
		assert!(snap_tokens.contains("pubconstSCHEMA_SHA256:&'staticstr="));
		assert!(snap_tokens.contains("size_of::<<UpdateIxas::pina::PinaPodFixed>::Zc>()==9usize"));

		// Invalid discriminator hex inside a snapshot manifest surfaces a syn::Error.
		let mut bad_disc_snap = snap_manifest.clone();
		for history in bad_disc_snap.contracts.values_mut() {
			history.identity.discriminator_hex = "zz".to_owned();
		}
		assert!(
			resolve_instruction_expansion(
				&item,
				LayoutKind::Fixed,
				None,
				Some(&bad_disc_snap),
				Path::new("."),
				"",
			)
			.is_err()
		);

		let env_manifest = manifest_for(&item, ContractKind::Instruction, MigrationAuto::all());
		let env_res = resolve_instruction_expansion(
			&item,
			LayoutKind::Fixed,
			Some(true),
			Some(&env_manifest),
			Path::new("."),
			"",
		)
		.expect("envelope");
		assert!(extract_snapshot(env_res).is_none());

		// Unsupported Rust ABI type on an enveloped struct surfaces a syn::Error.
		let bad_item: ItemStruct = syn::parse_quote! {
			struct UpdateIx {
				bad: usize,
			}
		};
		assert!(
			MigrationExpansion::load(
				&bad_item,
				ContractKind::Instruction,
				LayoutKind::Fixed,
				&env_manifest,
				Path::new("."),
				"",
			)
			.is_err()
		);

		// Instruction versions older than `MAX_INLINE_STEPS` (8) reject with `MigrationRequired`:
		// for `current = 10`, v0 (span 10) and v1 (span 9) reject while v2 (span 8) migrates inline.
		let mut long_ix_versions = vec![SchemaVersion {
			schema: schema_of(LayoutKind::Fixed, &[("value", "u64")]),
			process: None,
			transition: None,
		}];
		for _ in 0..10 {
			long_ix_versions.push(automatic_version(schema_of(
				LayoutKind::Fixed,
				&[("value", "u64")],
			)));
		}
		let long_ix = make_expansion(ContractKind::Instruction, "UpdateIx", long_ix_versions);
		let long_ix_tokens = squeeze(
			long_ix
				.instruction_implementation(&crate_path, &name)
				.expect("long ix"),
		);
		assert!(
			long_ix_tokens
				.contains("0u32=>Err(::pina::PinaProgramError::MigrationRequired.into())")
		);
		assert!(
			long_ix_tokens
				.contains("1u32=>Err(::pina::PinaProgramError::MigrationRequired.into())")
		);
		assert!(
			!long_ix_tokens
				.contains("2u32=>Err(::pina::PinaProgramError::MigrationRequired.into())")
		);

		// 2. `layout_proof_tokens` covers Fixed, Compact, and invalid schema Err.
		let defined = BTreeMap::new();
		let compact_proof = squeeze(layout_proof_tokens(
			&crate_path,
			&name,
			&schema_of(LayoutKind::Compact, &[("label", "String<4>")]),
			&defined,
			1,
			1,
		));
		assert!(compact_proof.contains("HEADER_SIZE==3usize"));
		assert!(compact_proof.contains("MAX_SIZE==7usize"));
		let invalid_schema = DataSchema {
			layout: LayoutKind::Fixed,
			fields: vec![pina_abi::FieldSchema {
				name: "bad".to_owned(),
				rust_type: "UnknownType".to_owned(),
			}],
		};
		assert!(
			layout_proof_tokens(&crate_path, &name, &invalid_schema, &defined, 1, 0).is_empty()
		);

		// 3. `manifest_dependency_tokens_for` covers None and Some.
		assert!(manifest_dependency_tokens_for(None).is_empty());
		let dep_tokens = squeeze(manifest_dependency_tokens_for(Some((
			PathBuf::from("."),
			"../".to_owned(),
		))));
		assert!(dep_tokens.contains("/../migrations/manifest.json"));

		// 4. `load_cached_manifest` hits cache on repeated reads, evicts on delete, and surfaces non-NotFound I/O errors.
		let cache_manifest = manifest_for(&item, ContractKind::Account, MigrationAuto::all());
		let temp = TempDir::new().expect("tempdir");
		let path = write_manifest(temp.path(), &encode(&cache_manifest));
		let first = load_cached_manifest(&path)
			.ok()
			.flatten()
			.expect("first load");
		let second = load_cached_manifest(&path)
			.ok()
			.flatten()
			.expect("cached load");
		assert!(Arc::ptr_eq(&first, &second));
		std::fs::remove_file(&path).expect("remove manifest");
		assert!(load_cached_manifest(&path).ok().flatten().is_none());

		// A path traversing a regular file produces a non-NotFound metadata error (`ENOTDIR`).
		let blocker = temp.path().join("not_a_dir");
		std::fs::write(&blocker, b"x").expect("write blocker");
		assert!(matches!(
			load_cached_manifest(&blocker.join("manifest.json")),
			Err(ManifestLoadError::Io(_))
		));
	}

	#[test]
	fn manifest_account_ladder_discovers_v0_and_multiversion_manifests() {
		struct ManifestDirGuard;
		impl Drop for ManifestDirGuard {
			fn drop(&mut self) {
				TEST_MANIFEST_DIR.with(|dir| *dir.borrow_mut() = None);
			}
		}
		let _guard = ManifestDirGuard;
		let enum_name: syn::Ident = syn::parse_quote!(ProgramIx);

		// 1. Directory with no manifest returns an empty v0-only ladder.
		let empty_dir = TempDir::new().expect("empty tempdir");
		TEST_MANIFEST_DIR.with(|dir| *dir.borrow_mut() = Some(empty_dir.path().to_path_buf()));
		let (ladder, all_v0) = manifest_account_ladder(&enum_name).expect("empty ladder");
		assert!(ladder.is_empty());
		assert!(all_v0);

		// 2. Manifest with a single v0 account reports its ident and `all_v0 == true`.
		let item = item_struct("State");
		let mut manifest = manifest_for(&item, ContractKind::Account, MigrationAuto::all());
		let v0_dir = TempDir::new().expect("v0 tempdir");
		write_manifest(v0_dir.path(), &encode(&manifest));
		TEST_MANIFEST_DIR.with(|dir| *dir.borrow_mut() = Some(v0_dir.path().to_path_buf()));
		let (ladder, all_v0) = manifest_account_ladder(&enum_name).expect("v0 ladder");
		assert_eq!(ladder.len(), 1);
		assert_eq!(ladder[0], "State");
		assert!(all_v0);

		// 3. Advancing the account to v1 flips `all_v0` to `false`.
		for history in manifest.contracts.values_mut() {
			history.versions.push(automatic_version(schema_of(
				LayoutKind::Fixed,
				&[("value", "u64"), ("extra", "u8")],
			)));
		}
		let v1_dir = TempDir::new().expect("v1 tempdir");
		write_manifest(v1_dir.path(), &encode(&manifest));
		TEST_MANIFEST_DIR.with(|dir| *dir.borrow_mut() = Some(v1_dir.path().to_path_buf()));
		let (ladder, all_v0) = manifest_account_ladder(&enum_name).expect("v1 ladder");
		assert_eq!(ladder.len(), 1);
		assert_eq!(ladder[0], "State");
		assert!(!all_v0);
	}

	#[test]
	fn versioned_view_implementation_emits_enum_and_host_stack_frame_allow() {
		let crate_path: syn::Path = syn::parse_quote!(::pina);
		let name: syn::Ident = syn::parse_quote!(Vault);
		let visibility: syn::Visibility = syn::parse_quote!(pub);
		let expansion = make_expansion(
			ContractKind::Account,
			"Vault",
			vec![
				SchemaVersion {
					schema: schema_of(LayoutKind::Fixed, &[("amount", "u64")]),
					process: None,
					transition: None,
				},
				automatic_version(schema_of(
					LayoutKind::Fixed,
					&[("amount", "u64"), ("bump", "u8")],
				)),
			],
		);
		let rendered: String = expansion
			.versioned_view_implementation(&crate_path, &name, &visibility)
			.to_string()
			.chars()
			.filter(|ch| !ch.is_whitespace())
			.collect();
		assert!(
			rendered.contains("pubenumVaultVersioned"),
			"expected versioned view enum: {rendered}"
		);
		assert!(
			rendered.contains("fntry_from_bytes_versioned"),
			"expected try_from_bytes_versioned helper: {rendered}"
		);
		assert!(
			rendered.contains(
				r#"#[cfg_attr(not(target_arch="bpf"),allow(clippy::large_stack_frames))]implVault{"#
			),
			"expected host-only large_stack_frames allow on versioned view impl: {rendered}"
		);
	}

	#[test]
	fn defined_struct_migrations_expand_fixed_compact_and_event_contracts() {
		fn squeeze(tokens: proc_macro2::TokenStream) -> String {
			tokens
				.to_string()
				.chars()
				.filter(|ch| !ch.is_whitespace())
				.collect()
		}

		let crate_path: syn::Path = syn::parse_quote!(::pina);
		let mut defined = BTreeMap::new();
		defined.insert(
			"OrderSide".to_owned(),
			DefinedTypeSchema::Enum {
				repr: pina_abi::EnumRepr::U8,
				variants: vec![
					pina_abi::EnumVariantSchema {
						name: "Bid".to_owned(),
						value: 0,
					},
					pina_abi::EnumVariantSchema {
						name: "Ask".to_owned(),
						value: 1,
					},
				],
			},
		);
		defined.insert(
			"FeeTier".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![
					pina_abi::FieldSchema {
						name: "bps".to_owned(),
						rust_type: "u16".to_owned(),
					},
					pina_abi::FieldSchema {
						name: "side".to_owned(),
						rust_type: "OrderSide".to_owned(),
					},
				],
			},
		);

		let v0 = DataSchema::try_new_with_defined(
			LayoutKind::Fixed,
			vec![pina_abi::FieldSchema {
				name: "authority".to_owned(),
				rust_type: "Address".to_owned(),
			}],
			&defined,
		)
		.expect("v0 schema");
		let v1 = DataSchema::try_new_with_defined(
			LayoutKind::Fixed,
			vec![
				pina_abi::FieldSchema {
					name: "authority".to_owned(),
					rust_type: "Address".to_owned(),
				},
				pina_abi::FieldSchema {
					name: "tier".to_owned(),
					rust_type: "FeeTier".to_owned(),
				},
			],
			&defined,
		)
		.expect("v1 schema");

		let expansion = MigrationExpansion {
			current_version: 1,
			version_type: MigrationVersionType::U8,
			discriminator_bytes: 1,
			discriminator_value: 1,
			history: ContractHistory {
				identity: ContractIdentity::try_new(ContractKind::Account, 1, 1)
					.expect("account identity"),
				rust_name: "MarketState".to_owned(),
				envelope: true,
				versions: vec![
					SchemaVersion {
						schema: v0,
						process: None,
						transition: None,
					},
					SchemaVersion {
						schema: v1,
						process: None,
						transition: Some(Transition {
							mode: TransitionMode::Automatic,
							renames: Vec::new(),
							implementation_sha256: None,
						}),
					},
				],
			},
			defined_types: defined.clone(),
			manifest_prefix: String::new(),
		};

		let struct_name: syn::Ident = syn::parse_quote!(MarketState);
		let vis: syn::Visibility = syn::parse_quote!(pub);
		let account_tokens = squeeze(
			expansion
				.account_implementation(&crate_path, &struct_name, &vis)
				.expect("fixed account with defined struct should expand")
				.expect("multi-version account emits migration impl"),
		);
		// v0 is 1 (disc) + 1 (ver) + 32 (Address) = 34; v1 adds 3-byte FeeTier = 37.
		assert!(account_tokens.contains("34usize"));
		assert!(account_tokens.contains("37usize"));

		// Compact layout proof with a Vec<FeeTier, 4> tail resolves 3-byte element size.
		let compact_schema = DataSchema::try_new_with_defined(
			LayoutKind::Compact,
			vec![
				pina_abi::FieldSchema {
					name: "primary".to_owned(),
					rust_type: "FeeTier".to_owned(),
				},
				pina_abi::FieldSchema {
					name: "tiers".to_owned(),
					rust_type: "Vec<FeeTier, 4>".to_owned(),
				},
			],
			&defined,
		)
		.expect("compact schema");
		let compact_proof = squeeze(layout_proof_tokens(
			&crate_path,
			&struct_name,
			&compact_schema,
			&defined,
			1,
			1,
		));
		// Header: 1 (disc) + 1 (ver) + 3 (primary) + 2 (vec prefix) = 7.
		// Max: 7 + 4 * 3 = 19.
		assert!(compact_proof.contains("HEADER_SIZE==7usize"));
		assert!(compact_proof.contains("MAX_SIZE==19usize"));
	}
}
