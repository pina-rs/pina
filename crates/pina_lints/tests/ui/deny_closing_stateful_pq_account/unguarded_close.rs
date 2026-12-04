// normalize-stderr-test: "\n$" -> ""

#![allow(dead_code)]

struct Account;

impl Account {
	fn close_account_zeroed(&self) {}

	fn close_with_recipient(&self) {}
}

struct WinternitzVerifier;

impl WinternitzVerifier {
	fn verify(_pk: &[u8], _msg: &[u8], _sig: &[u8]) {}
}

fn assert_stateful_account_non_closable(_is_stateful: bool) {}

fn process_authorize_winternitz(pk: &[u8], msg: &[u8], sig: &[u8]) {
	WinternitzVerifier::verify(pk, msg, sig);
}

fn process_unguarded_close(vault: &Account) {
	vault.close_account_zeroed();
}

fn process_unguarded_close_with_recipient(vault: &Account) {
	vault.close_with_recipient();
}

fn process_guarded_close(vault: &Account) {
	assert_stateful_account_non_closable(true);
	vault.close_account_zeroed();
}

#[allow(deny_closing_stateful_pq_account)]
fn process_allowlisted_aux_close(aux: &Account) {
	aux.close_account_zeroed();
}

fn main() {}

// compile-fail
