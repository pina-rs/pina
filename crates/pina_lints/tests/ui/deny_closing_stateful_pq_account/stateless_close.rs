// normalize-stderr-test: "\n$" -> ""

#![allow(dead_code)]

struct Account;

impl Account {
	fn close_account_zeroed(&self) {}
}

fn process_close_stateless_vault(vault: &Account) {
	vault.close_account_zeroed();
}

fn main() {}

// check-pass
