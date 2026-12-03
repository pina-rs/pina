#![cfg(feature = "quantum")]
#![allow(missing_docs)]
#![allow(unsafe_code)]

use pina::Address;
use pina::ProgramError;
use pina::quantum::*;

#[test]
fn signature_scheme_round_trip_and_properties() {
	let all = [
		(0, SignatureScheme::Ed25519, false, false),
		(1, SignatureScheme::Winternitz, true, true),
		(2, SignatureScheme::Xmss, true, true),
		(3, SignatureScheme::Falcon512, true, false),
		(4, SignatureScheme::MlDsa44, true, false),
		(5, SignatureScheme::SlhDsaSha2_128s, true, false),
	];

	for (wire, scheme, is_pq, is_stateful) in all {
		assert_eq!(SignatureScheme::from_u8(wire), Some(scheme));
		assert_eq!(scheme.as_u8(), wire);
		assert_eq!(scheme.is_post_quantum(), is_pq);
		assert_eq!(scheme.is_stateful(), is_stateful);
	}

	assert_eq!(SignatureScheme::from_u8(6), None);
	assert_eq!(SignatureScheme::from_u8(255), None);
}

#[test]
fn hashed_identity_and_domain_digest_prevent_cross_scheme_and_cross_program_collisions() {
	let key_bytes = [0x42u8; 64];
	let h_falcon = hash_identity(SignatureScheme::Falcon512, &key_bytes);
	let h_mldsa = hash_identity(SignatureScheme::MlDsa44, &key_bytes);
	let h_winternitz = hash_identity(SignatureScheme::Winternitz, &key_bytes);
	assert_ne!(h_falcon, h_mldsa);
	assert_ne!(h_falcon, h_winternitz);

	assert_eq!(
		assert_identity_commitment(SignatureScheme::Falcon512, &key_bytes, &h_falcon),
		Ok(())
	);
	assert_eq!(
		assert_identity_commitment(SignatureScheme::MlDsa44, &key_bytes, &h_falcon),
		Err(ProgramError::InvalidAccountData)
	);

	let prog_a = Address::new_from_array([0x11; 32]);
	let prog_b = Address::new_from_array([0x22; 32]);
	let d1 = domain_digest(&prog_a, b"transfer", b"payload");
	let d2 = domain_digest(&prog_b, b"transfer", b"payload");
	let d3 = domain_digest(&prog_a, b"rotate", b"payload");
	assert_ne!(d1, d2);
	assert_ne!(d1, d3);
}

#[test]
fn aligned_offset_and_subslice_helpers_enforce_alignment_and_bounds() {
	assert_eq!(aligned_offset(0, 4), Some(0));
	assert_eq!(aligned_offset(1, 4), Some(4));
	assert_eq!(aligned_offset(4, 4), Some(4));
	assert_eq!(aligned_offset(5, 8), Some(8));
	assert_eq!(aligned_offset(1, 0), None);
	assert_eq!(aligned_offset(1, 3), None);
	assert_eq!(aligned_offset(usize::MAX, 4), None);

	#[repr(align(8))]
	struct AlignedBuf([u8; 32]);

	let mut buf = AlignedBuf([0u8; 32]);
	buf.0[4..12].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);

	let ro = aligned_subslice(&buf.0, 4, 8, 4)
		.unwrap_or_else(|e| panic!("aligned_subslice failed: {e:?}"));
	assert_eq!(ro, &[1, 2, 3, 4, 5, 6, 7, 8]);

	let rw = aligned_subslice_mut(&mut buf.0, 8, 8, 8)
		.unwrap_or_else(|e| panic!("aligned_subslice_mut failed: {e:?}"));
	rw.copy_from_slice(&[9u8; 8]);
	assert_eq!(&buf.0[8..16], &[9u8; 8]);

	// Misaligned offsets and non-power-of-two alignments fail closed.
	assert_eq!(
		aligned_subslice(&buf.0, 1, 4, 4),
		Err(ProgramError::InvalidAccountData)
	);
	assert_eq!(
		aligned_subslice(&buf.0, 0, 4, 3),
		Err(ProgramError::InvalidAccountData)
	);
	assert_eq!(
		aligned_subslice(&buf.0, 28, 8, 4),
		Err(ProgramError::InvalidAccountData)
	);
	assert_eq!(
		aligned_subslice(&buf.0, usize::MAX, 4, 4),
		Err(ProgramError::InvalidAccountData)
	);
	assert_eq!(
		aligned_subslice_mut(&mut buf.0, 1, 4, 4),
		Err(ProgramError::InvalidAccountData)
	);
	assert_eq!(
		aligned_subslice_mut(&mut buf.0, 0, 4, 3),
		Err(ProgramError::InvalidAccountData)
	);
	assert_eq!(
		aligned_subslice_mut(&mut buf.0, 28, 8, 4),
		Err(ProgramError::InvalidAccountData)
	);
	assert_eq!(
		aligned_subslice_mut(&mut buf.0, usize::MAX, 4, 4),
		Err(ProgramError::InvalidAccountData)
	);
}

#[test]
fn staged_account_math_chunks_and_ready_guards() {
	assert_eq!(
		StagedAccountStatus::from_u8(0),
		Some(StagedAccountStatus::Incomplete)
	);
	assert_eq!(
		StagedAccountStatus::from_u8(1),
		Some(StagedAccountStatus::Ready)
	);
	assert_eq!(StagedAccountStatus::from_u8(2), None);
	assert_eq!(StagedAccountStatus::Incomplete.as_u8(), 0);
	assert_eq!(StagedAccountStatus::Ready.as_u8(), 1);

	assert_eq!(staged_growth_steps(0), 1);
	assert_eq!(staged_growth_steps(10_240), 1);
	assert_eq!(staged_growth_steps(10_241), 2);
	assert_eq!(staged_growth_steps(21_932), 3);

	assert_eq!(next_staged_len(0, 21_932), Ok(10_240));
	assert_eq!(next_staged_len(10_240, 21_932), Ok(20_480));
	assert_eq!(next_staged_len(20_480, 21_932), Ok(21_932));
	assert_eq!(
		next_staged_len(21_932, 21_932),
		Err(ProgramError::InvalidArgument)
	);

	let mut storage = [0u8; 40];
	assert_eq!(
		write_staged_chunk(&mut storage, 8, 0, &[1, 2, 3, 4], 32),
		Ok(())
	);
	assert_eq!(
		write_staged_chunk(&mut storage, 8, 4, &[5, 6, 7, 8], 32),
		Ok(())
	);
	assert_eq!(&storage[8..16], &[1, 2, 3, 4, 5, 6, 7, 8]);

	// Exceeding target_payload_len, overflowing offset, or exceeding allocated storage fails.
	assert_eq!(
		write_staged_chunk(&mut storage, 8, 30, &[1, 2, 3], 32),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		write_staged_chunk(&mut storage, 8, usize::MAX, &[1], 32),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		write_staged_chunk(&mut storage, usize::MAX, 1, &[1], 32),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		write_staged_chunk(&mut storage, usize::MAX - 2, 0, &[1, 2, 3], 32),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		write_staged_chunk(&mut storage[..12], 8, 0, &[1, 2, 3, 4, 5], 32),
		Err(ProgramError::AccountDataTooSmall)
	);

	assert_eq!(
		assert_staged_ready(StagedAccountStatus::Incomplete.as_u8(), 40, 40),
		Err(ProgramError::UninitializedAccount)
	);
	assert_eq!(
		assert_staged_ready(StagedAccountStatus::Ready.as_u8(), 32, 40),
		Err(ProgramError::InvalidAccountData)
	);
	assert_eq!(
		assert_staged_ready(StagedAccountStatus::Ready.as_u8(), 40, 40),
		Ok(())
	);
}

#[test]
fn stateful_ots_and_xmss_guards_prevent_leaf_reuse_and_closing() {
	assert_eq!(assert_monotonic_leaf(0, 0, 256), Ok(1));
	assert_eq!(assert_monotonic_leaf(1, 5, 256), Ok(6));
	assert_eq!(
		assert_monotonic_leaf(5, 4, 256),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		assert_monotonic_leaf(0, 256, 256),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		assert_monotonic_leaf(u32::MAX, u32::MAX, u32::MAX),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		assert_monotonic_leaf(u32::MAX - 1, u32::MAX, u32::MAX),
		Err(ProgramError::InvalidInstructionData)
	);

	assert_eq!(assert_stateful_account_non_closable(false), Ok(()));
	assert_eq!(
		assert_stateful_account_non_closable(true),
		Err(ProgramError::InvalidAccountData)
	);
}

#[test]
fn keccak_p1600_matches_fips_202_sha3_256_empty_vector_and_validates_rounds() {
	// NIST FIPS 202 SHA3-256("") = a7ffc6f8bf1ed76651c14756a061d662f580ff4de43b49fa82d80a4b80f8434a
	// Rate for SHA3-256 is 136 bytes (17 lanes); domain suffix is 0x06, pad bit 0x80 at byte 135.
	let mut state = [0u64; KECCAK_P1600_LANES];
	state[0] ^= 0x06;
	state[16] ^= 0x8000_0000_0000_0000;
	keccak_f1600(&mut state);

	let mut digest = [0u8; 32];
	for (chunk, lane) in digest.chunks_exact_mut(8).zip(state.iter().take(4)) {
		chunk.copy_from_slice(&lane.to_le_bytes());
	}
	assert_eq!(
		digest,
		[
			0xa7, 0xff, 0xc6, 0xf8, 0xbf, 0x1e, 0xd7, 0x66, 0x51, 0xc1, 0x47, 0x56, 0xa0, 0x61,
			0xd6, 0x62, 0xf5, 0x80, 0xff, 0x4d, 0xe4, 0x3b, 0x49, 0xfa, 0x82, 0xd8, 0x0a, 0x4b,
			0x80, 0xf8, 0x43, 0x4a,
		]
	);

	// 1-round Keccak-p[1600, 1] on the zero state applies only the final round constant KECCAK_RC[23].
	let mut one_round = [0u64; KECCAK_P1600_LANES];
	assert_eq!(keccak_p1600(&mut one_round, 1), Ok(()));
	assert_eq!(one_round[0], 0x8000_0000_8000_8008);
	assert_eq!(&one_round[1..], &[0u64; 24]);

	// Turbo 12-round permutation differs from 24-round; 0 and >24 rounds are rejected.
	let mut turbo = [0u64; KECCAK_P1600_LANES];
	assert_eq!(keccak_p1600(&mut turbo, KECCAK_P1600_TURBO_ROUNDS), Ok(()));
	assert_ne!(turbo, [0u64; KECCAK_P1600_LANES]);
	assert_ne!(turbo, one_round);
	assert_eq!(
		keccak_p1600(&mut turbo, 0),
		Err(ProgramError::InvalidArgument)
	);
	assert_eq!(
		keccak_p1600(&mut turbo, 25),
		Err(ProgramError::InvalidArgument)
	);
}

#[test]
fn verify_by_scheme_rejects_unimplemented_schemes() {
	assert_eq!(
		verify_by_scheme(SignatureScheme::Ed25519, &[], b"msg", &[]),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		verify_by_scheme(SignatureScheme::SlhDsaSha2_128s, &[], b"msg", &[]),
		Err(ProgramError::InvalidInstructionData)
	);
}

#[cfg(feature = "quantum-winternitz")]
#[test]
fn winternitz_verifier_round_trips_valid_signature_and_rejects_tampered() {
	use solana_winternitz::hazmat::SecretKey;

	let mut counter = 1u64;
	let mut fill = |buf: &mut [u8]| {
		for byte in buf.iter_mut() {
			counter = counter.wrapping_mul(6364136223846793005).wrapping_add(1);
			*byte = (counter >> 56) as u8;
		}
		Ok(())
	};
	let sk = SecretKey::generate(&mut fill)
		.unwrap_or_else(|e| panic!("winternitz keygen failed: {e:?}"));
	let vk = sk.verifying_key();
	let program_id = Address::new_from_array([0x33; 32]);
	let digest = domain_digest(&program_id, b"winternitz-test", b"authorize 100");
	let sig = sk
		.sign_at(0, &digest, &mut fill)
		.unwrap_or_else(|e| panic!("winternitz sign failed: {e:?}"));

	assert_eq!(
		WinternitzVerifier::verify(vk.as_ref(), &digest, sig.as_ref()),
		Ok(())
	);
	assert_eq!(
		verify_by_scheme(
			SignatureScheme::Winternitz,
			vk.as_ref(),
			&digest,
			sig.as_ref()
		),
		Ok(())
	);

	// Wrong message length, wrong digest, or truncated key/sig fails.
	assert_eq!(
		WinternitzVerifier::verify(vk.as_ref(), b"short", sig.as_ref()),
		Err(ProgramError::InvalidInstructionData)
	);
	let mut bad_digest = digest;
	bad_digest[0] ^= 0xFF;
	assert_eq!(
		WinternitzVerifier::verify(vk.as_ref(), &bad_digest, sig.as_ref()),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		WinternitzVerifier::verify(&[], &digest, sig.as_ref()),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		WinternitzVerifier::verify(vk.as_ref(), &digest, &[]),
		Err(ProgramError::InvalidInstructionData)
	);
}

#[cfg(feature = "quantum-xmss")]
#[test]
fn xmss_verifier_round_trips_and_extracts_monotonic_leaf() {
	use solana_xmss::hazmat::SecretKey;

	let mut counter = 7u64;
	let mut fill = |buf: &mut [u8]| {
		for byte in buf.iter_mut() {
			counter = counter
				.wrapping_mul(6364136223846793005)
				.wrapping_add(1442695040888963407);
			*byte = (counter >> 56) as u8;
		}
		Ok(())
	};
	let sk = SecretKey::generate(&mut fill).unwrap_or_else(|e| panic!("xmss keygen failed: {e:?}"));
	let vk = sk.verifying_key();
	let program_id = Address::new_from_array([0x44; 32]);
	let digest = domain_digest(&program_id, b"xmss-test", b"leaf 3");
	let sig = sk
		.sign_at(3, &digest, &mut fill)
		.unwrap_or_else(|e| panic!("xmss sign failed: {e:?}"));

	let leaf = XmssVerifier::extract_leaf(sig.as_ref())
		.unwrap_or_else(|e| panic!("extract_leaf failed: {e:?}"));
	assert_eq!(leaf, 3);
	assert_eq!(assert_monotonic_leaf(0, leaf, xmss::LEAVES), Ok(4));
	assert_eq!(
		XmssVerifier::verify(vk.as_ref(), &digest, sig.as_ref()),
		Ok(())
	);
	assert_eq!(
		verify_by_scheme(SignatureScheme::Xmss, vk.as_ref(), &digest, sig.as_ref()),
		Ok(())
	);

	// Bad lengths / tampered digest rejected.
	assert_eq!(
		XmssVerifier::extract_leaf(&[]),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		XmssVerifier::verify(vk.as_ref(), b"too-short", sig.as_ref()),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		XmssVerifier::verify(&[], &digest, sig.as_ref()),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		XmssVerifier::verify(vk.as_ref(), &digest, &[]),
		Err(ProgramError::InvalidInstructionData)
	);
	let mut bad_digest = digest;
	bad_digest[0] ^= 1;
	assert_eq!(
		XmssVerifier::verify(vk.as_ref(), &bad_digest, sig.as_ref()),
		Err(ProgramError::InvalidInstructionData)
	);
}

#[cfg(feature = "quantum-falcon")]
#[test]
fn falcon512_verifier_validates_raw_and_prepared_key_paths() {
	const MSG: &[u8] = b"pina post-quantum test vector";
	const PK: &[u8; falcon512::FALCON_512_PUBKEY_LEN] =
		include_bytes!("fixtures/pq/falcon512_pk.bin");
	const SIG: &[u8; falcon512::FALCON_512_SIGNATURE_LEN] =
		include_bytes!("fixtures/pq/falcon512_sig.bin");

	assert_eq!(Falcon512Verifier::verify(PK, MSG, SIG), Ok(()));
	assert_eq!(
		verify_by_scheme(SignatureScheme::Falcon512, PK, MSG, SIG),
		Ok(())
	);
	assert_eq!(
		Falcon512Verifier::verify(PK, b"tampered message", SIG),
		Err(ProgramError::InvalidInstructionData)
	);

	let prepared = falcon512::Falcon512Pubkey::<false>::from_ref(PK).prepare_pubkey();
	assert_eq!(
		Falcon512PreparedVerifier::verify(prepared.as_bytes(), MSG, SIG),
		Ok(())
	);
	assert_eq!(
		Falcon512PreparedVerifier::verify(prepared.as_bytes(), b"tampered message", SIG),
		Err(ProgramError::InvalidInstructionData)
	);

	// Wrong key and signature lengths rejected.
	assert!(Falcon512Verifier::verify(&[], MSG, SIG).is_err());
	assert!(Falcon512Verifier::verify(PK, MSG, &[]).is_err());
	assert!(Falcon512PreparedVerifier::verify(&[], MSG, SIG).is_err());
	assert!(Falcon512PreparedVerifier::verify(prepared.as_bytes(), MSG, &[]).is_err());
}

#[cfg(feature = "quantum-mldsa")]
#[test]
fn mldsa44_verifier_validates_raw_and_aligned_prepared_key_paths() {
	const MSG: &[u8] = b"pina post-quantum test vector";
	const PK: &[u8; ml_dsa::ml_dsa_44::PUBLIC_KEY_LEN] =
		include_bytes!("fixtures/pq/mldsa44_pk.bin");
	const SIG: &[u8; ml_dsa::ml_dsa_44::SIGNATURE_LEN] =
		include_bytes!("fixtures/pq/mldsa44_sig.bin");

	assert_eq!(MlDsa44Verifier::verify(PK, MSG, SIG), Ok(()));
	assert_eq!(
		verify_by_scheme(SignatureScheme::MlDsa44, PK, MSG, SIG),
		Ok(())
	);
	assert_eq!(
		MlDsa44Verifier::verify(PK, b"tampered message", SIG),
		Err(ProgramError::InvalidInstructionData)
	);

	// Prepare in-place into a 4-byte-aligned buffer (off the stack in production
	// accounts) and verify both valid and tampered signatures.
	#[repr(align(4))]
	struct AlignedMlDsaPrepared([u8; ml_dsa::ml_dsa_44::PreparedVerifyingKey::<false>::BYTE_LEN]);
	let mut prepared =
		AlignedMlDsaPrepared([0u8; ml_dsa::ml_dsa_44::PreparedVerifyingKey::<false>::BYTE_LEN]);
	let vk = ml_dsa::ml_dsa_44::VerifyingKey::<false>::ref_from_bytes(PK)
		.unwrap_or_else(|e| panic!("vk ref failed: {e:?}"));
	let pvk_mut = ml_dsa::ml_dsa_44::PreparedVerifyingKey::<false>::mut_from_bytes(&mut prepared.0)
		.unwrap_or_else(|e| panic!("pvk mut failed: {e:?}"));
	vk.prepare_into(pvk_mut);

	assert_eq!(
		MlDsa44PreparedVerifier::verify(&prepared.0, MSG, SIG),
		Ok(())
	);
	assert_eq!(
		MlDsa44PreparedVerifier::verify(&prepared.0, b"tampered message", SIG),
		Err(ProgramError::InvalidInstructionData)
	);

	// Wrong key and signature lengths rejected.
	assert_eq!(
		MlDsa44Verifier::verify(&[], MSG, SIG),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		MlDsa44Verifier::verify(PK, MSG, &[]),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		MlDsa44PreparedVerifier::verify(&[], MSG, SIG),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		MlDsa44PreparedVerifier::verify(&prepared.0, MSG, &[]),
		Err(ProgramError::InvalidInstructionData)
	);
}

#[cfg(feature = "account-resize")]
#[test]
fn staged_program_account_create_and_grow_builders_work_on_host() {
	use pinocchio::AccountView;
	use pinocchio::account::NOT_BORROWED;
	use pinocchio::account::RuntimeAccount;
	use pinocchio::sysvars::rent::Rent;

	#[repr(C, align(8))]
	struct TestAccount<const N: usize> {
		header: RuntimeAccount,
		data: [u8; N],
	}

	impl<const N: usize> TestAccount<N> {
		fn new(address: Address, owner: Address, lamports: u64, data_len: usize) -> Self {
			Self {
				header: RuntimeAccount {
					borrow_state: NOT_BORROWED,
					is_signer: 1,
					is_writable: 1,
					executable: 0,
					padding: (data_len as u32).to_le_bytes(),
					address,
					owner,
					lamports,
					data_len: data_len as u64,
				},
				data: [0; N],
			}
		}

		fn begin_next_instruction(&mut self) {
			self.header.padding = (self.header.data_len as u32).to_le_bytes();
		}

		fn view(&mut self) -> AccountView {
			unsafe { AccountView::new_unchecked(&raw mut self.header) }
		}
	}

	let rent_bytes = pinocchio::sysvars::rent::DEFAULT_LAMPORTS_PER_BYTE.to_le_bytes();
	let rent = unsafe { Rent::from_bytes_unchecked(&rent_bytes) };
	let owner = Address::new_from_array([0x99; 32]);
	let seeds: &[&[u8]] = &[b"staged-pq-key"];
	let (pda, bump) = pina::try_find_program_address(seeds, &owner)
		.unwrap_or_else(|| panic!("derive staged PDA"));

	let mut payer_acct =
		TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 10_000_000_000, 0);
	let mut target_acct = TestAccount::<24_576>::new(pda, owner, 0, 0);
	let payer = payer_acct.view();
	let mut target = target_acct.view();

	// Zero target space fails immediately.
	assert_eq!(
		CreateStagedProgramAccount {
			account: &mut target,
			payer: &payer,
			owner: &owner,
			seeds,
			bump,
			target_space: 0,
			fund_full_rent: true,
		}
		.invoke_with_rent(rent),
		Err(ProgramError::InvalidArgument)
	);

	// Live `Rent::get()` fails with UnsupportedSysvar on host (exercises `invoke()`).
	assert_eq!(
		CreateStagedProgramAccount {
			account: &mut target,
			payer: &payer,
			owner: &owner,
			seeds,
			bump,
			target_space: 21_932,
			fund_full_rent: true,
		}
		.invoke(),
		Err(ProgramError::UnsupportedSysvar)
	);

	// Wrong bump fails with InvalidSeeds.
	assert_eq!(
		CreateStagedProgramAccount {
			account: &mut target,
			payer: &payer,
			owner: &owner,
			seeds,
			bump: bump.wrapping_add(1),
			target_space: 21_932,
			fund_full_rent: false,
		}
		.invoke_with_rent(rent),
		Err(ProgramError::InvalidSeeds)
	);

	// Single-step account (target_space <= 10 KiB) skips the extra top-up transfer.
	let small = CreateStagedProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		bump,
		target_space: 1_024,
		fund_full_rent: true,
	}
	.invoke_with_rent(rent)
	.unwrap_or_else(|e| panic!("small staged create failed: {e:?}"));
	assert_eq!(
		small,
		StagedCreateOutcome {
			allocated_space: 1_024,
			prefunded_lamports: 0,
		}
	);

	// Exact 10 KiB boundary (target_space == MAX_PERMITTED_DATA_INCREASE) also prefunds 0.
	let exact_chunk = CreateStagedProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		bump,
		target_space: MAX_PERMITTED_DATA_INCREASE,
		fund_full_rent: true,
	}
	.invoke_with_rent(rent)
	.unwrap_or_else(|e| panic!("exact-chunk staged create failed: {e:?}"));
	assert_eq!(
		exact_chunk,
		StagedCreateOutcome {
			allocated_space: MAX_PERMITTED_DATA_INCREASE,
			prefunded_lamports: 0,
		}
	);

	// Multi-step create with fund_full_rent = false skips the extra top-up transfer.
	let deferred_rent = CreateStagedProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		bump,
		target_space: 20_592,
		fund_full_rent: false,
	}
	.invoke_with_rent(rent)
	.unwrap_or_else(|e| panic!("deferred-rent staged create failed: {e:?}"));
	assert_eq!(
		deferred_rent,
		StagedCreateOutcome {
			allocated_space: MAX_PERMITTED_DATA_INCREASE,
			prefunded_lamports: 0,
		}
	);

	// Zero-rent sysvar skips the extra top-up transfer cleanly.
	let zero_rent_bytes = 0u64.to_le_bytes();
	let zero_rent = unsafe { Rent::from_bytes_unchecked(&zero_rent_bytes) };
	let zero_rent_outcome = CreateStagedProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		bump,
		target_space: 20_592,
		fund_full_rent: true,
	}
	.invoke_with_rent(zero_rent)
	.unwrap_or_else(|e| panic!("zero-rent staged create failed: {e:?}"));
	assert_eq!(
		zero_rent_outcome,
		StagedCreateOutcome {
			allocated_space: MAX_PERMITTED_DATA_INCREASE,
			prefunded_lamports: 0,
		}
	);

	// Valid create allocates the first 10 KiB chunk and pre-funds full rent.
	let expected_extra = rent
		.try_minimum_balance(20_592)
		.unwrap_or_else(|e| panic!("full rent: {e:?}"))
		- rent
			.try_minimum_balance(MAX_PERMITTED_DATA_INCREASE)
			.unwrap_or_else(|e| panic!("initial rent: {e:?}"));
	assert!(expected_extra > 0);
	let first = CreateStagedProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		bump,
		target_space: 20_592,
		fund_full_rent: true,
	}
	.invoke_with_rent(rent)
	.unwrap_or_else(|e| panic!("staged create failed: {e:?}"));
	assert_eq!(
		first,
		StagedCreateOutcome {
			allocated_space: MAX_PERMITTED_DATA_INCREASE,
			prefunded_lamports: expected_extra,
		}
	);

	// Now simulate the runtime having allocated 10_240 bytes, and grow step-by-step to 21_932.
	let mut payer_grow_acct =
		TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 10_000_000_000, 0);
	let mut growing_acct = TestAccount::<24_576>::new(pda, owner, 1_000_000_000, 10_240);
	let mut payer_grow = payer_grow_acct.view();
	let mut growing = growing_acct.view();

	// Live `Rent::get()` exercises `GrowStagedProgramAccount::invoke()`.
	assert_eq!(
		GrowStagedProgramAccount {
			account: &mut growing,
			payer: &mut payer_grow,
			owner: &owner,
			target_space: 21_932,
		}
		.invoke(),
		Err(ProgramError::UnsupportedSysvar)
	);

	let second = GrowStagedProgramAccount {
		account: &mut growing,
		payer: &mut payer_grow,
		owner: &owner,
		target_space: 21_932,
	}
	.invoke_with_rent(rent)
	.unwrap_or_else(|e| panic!("staged grow step 2 failed: {e:?}"));
	assert_eq!(second, 20_480);

	// Step 3 runs in the next top-level instruction, so the runtime snapshots
	// the new original data length (`20_480`) into `RuntimeAccount::padding`.
	growing_acct.begin_next_instruction();
	let mut growing = growing_acct.view();

	let third = GrowStagedProgramAccount {
		account: &mut growing,
		payer: &mut payer_grow,
		owner: &owner,
		target_space: 21_932,
	}
	.invoke_with_rent(rent)
	.unwrap_or_else(|e| panic!("staged grow step 3 failed: {e:?}"));
	assert_eq!(third, 21_932);
	assert_eq!(growing.data_len(), 21_932);

	// Further growth past target_space is rejected.
	assert_eq!(
		GrowStagedProgramAccount {
			account: &mut growing,
			payer: &mut payer_grow,
			owner: &owner,
			target_space: 21_932,
		}
		.invoke_with_rent(rent),
		Err(ProgramError::InvalidArgument)
	);
}
