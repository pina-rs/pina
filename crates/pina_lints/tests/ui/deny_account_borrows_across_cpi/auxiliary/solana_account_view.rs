pub struct AccountView;
pub struct RefMut;

impl Drop for RefMut {
	fn drop(&mut self) {}
}

impl AccountView {
	pub fn try_borrow_mut(&mut self) -> Result<RefMut, ()> {
		Ok(RefMut)
	}
}
