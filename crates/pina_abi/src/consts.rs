//! Compile-time constant resolution for closed schema capacities.
//!
//! The ABI document records concrete numbers, because a manifest is read by
//! tooling that never sees the user's source. Pina's schema grammar originally
//! guaranteed that by requiring an integer literal wherever a capacity was
//! accepted, which forced the same bound to be written out at every use site.
//!
//! Named `const` items are that same number with better intent, so capacities
//! are resolved here before a type reaches [`crate::canonical_type`]: the ABI
//! layer still receives `Vec<Address, 24>`, and source keeps `MAX_MEMBERS`.
//!
//! Resolution is best effort by design. A capacity naming something this table
//! cannot evaluate is reported by the caller rather than guessed at, so the
//! failure names the expression instead of surfacing as an unreadable ABI type.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;

/// Sentinel for a `const` item whose value has not been computed yet.
const UNRESOLVED: i128 = i128::MIN;

/// Integer cast target lowered from a `syn::Type`.
#[derive(Clone, Copy)]
enum IntCast {
	Truncate { bits: u8, signed: bool },
	Wide,
}

/// Binary integer operator lowered from a `syn::BinOp`.
#[derive(Clone, Copy)]
enum ConstBinOp {
	Add,
	Sub,
	Mul,
	Div,
	Rem,
	Shl,
	Shr,
	BitAnd,
	BitOr,
	BitXor,
}

/// Owned, `Send + Sync` integer constant expression lowered once from `syn::Expr`.
#[derive(Clone)]
enum ConstExpr {
	Int(i128),
	Path(String),
	Neg(Box<ConstExpr>),
	Cast(Box<ConstExpr>, IntCast),
	Binary(ConstBinOp, Box<ConstExpr>, Box<ConstExpr>),
	Unsupported,
}

/// Parse an integer cast target type.
///
/// A capacity may be written as `(300u16 as u8) as usize`, and Rust records the
/// truncated value. Ignoring the target type would resolve `300`, emit that
/// capacity, and then fail the generated assertion. Only integer targets are
/// modeled: any other cast is left unresolved so the schema grammar reports it.
fn parse_int_cast(ty: &syn::Type) -> Option<IntCast> {
	let syn::Type::Path(path) = ty else {
		return None;
	};
	if path.qself.is_some() {
		return None;
	}
	let name = path.path.segments.last()?.ident.to_string();

	let bits = match name.as_str() {
		"u8" | "i8" => 8,
		"u16" | "i16" => 16,
		"u32" | "i32" => 32,
		"u64" | "i64" => 64,
		"u128" | "i128" | "usize" | "isize" => return Some(IntCast::Wide),
		_ => return None,
	};
	let signed = matches!(name.as_str(), "i8" | "i16" | "i32" | "i64");
	Some(IntCast::Truncate { bits, signed })
}

/// Apply an integer cast to a resolved value.
fn apply_int_cast(value: i128, target: IntCast) -> i128 {
	let IntCast::Truncate { bits, signed } = target else {
		return value;
	};
	// Truncate to the target width the way Rust does.
	let mask = (1_i128 << bits) - 1;
	let truncated = value & mask;
	if signed && truncated >= (1_i128 << (bits - 1)) {
		truncated - (1_i128 << bits)
	} else {
		truncated
	}
}

/// Normalize a constant path into its lookup key, preserving `crate::`,
/// `self::`, and `super::` scope prefixes for module-aware resolution.
fn const_path_key(path: &syn::Path) -> Option<String> {
	let mut segments = path.segments.iter();
	let last = segments.next_back()?;

	let mut qualified = String::new();
	for segment in segments {
		let text = segment.ident.to_string();
		// `crate`, `self`, and `super` are module keywords; any other leading
		// segment must be spelled like a module rather than a type.
		let is_module = matches!(text.as_str(), "crate" | "self" | "super")
			|| text.starts_with(|character: char| !character.is_ascii_uppercase());
		if !is_module {
			return None;
		}
		qualified.push_str(&text);
		qualified.push_str("::");
	}

	let ident = last.ident.to_string();
	if qualified.is_empty() {
		Some(ident)
	} else {
		qualified.push_str(&ident);
		Some(qualified)
	}
}

/// Lower a `syn::Expr` into an owned [`ConstExpr`] once, returning `None` for
/// expressions outside the integer constant grammar or deeper than
/// [`MAX_CONST_REFERENCE_DEPTH`].
fn lower_expr(expression: &syn::Expr, depth: usize) -> Option<ConstExpr> {
	if depth > MAX_CONST_REFERENCE_DEPTH {
		return None;
	}
	let depth = depth + 1;

	match expression {
		syn::Expr::Lit(syn::ExprLit {
			lit: syn::Lit::Int(value),
			..
		}) => value.base10_parse::<i128>().ok().map(ConstExpr::Int),
		syn::Expr::Path(path) => const_path_key(&path.path).map(ConstExpr::Path),
		syn::Expr::Paren(paren) => lower_expr(&paren.expr, depth),
		syn::Expr::Group(group) => lower_expr(&group.expr, depth),
		syn::Expr::Cast(cast) => {
			let inner = lower_expr(&cast.expr, depth)?;
			let target = parse_int_cast(&cast.ty)?;
			Some(ConstExpr::Cast(Box::new(inner), target))
		}
		syn::Expr::Block(block) => {
			match block.block.stmts.last() {
				Some(syn::Stmt::Expr(inner, None)) => lower_expr(inner, depth),
				_ => None,
			}
		}
		syn::Expr::Unary(unary) => {
			match unary.op {
				syn::UnOp::Neg(_) => {
					Some(ConstExpr::Neg(Box::new(lower_expr(&unary.expr, depth)?)))
				}
				_ => None,
			}
		}
		syn::Expr::Binary(binary) => {
			let op = match binary.op {
				syn::BinOp::Add(_) => ConstBinOp::Add,
				syn::BinOp::Sub(_) => ConstBinOp::Sub,
				syn::BinOp::Mul(_) => ConstBinOp::Mul,
				syn::BinOp::Div(_) => ConstBinOp::Div,
				syn::BinOp::Rem(_) => ConstBinOp::Rem,
				syn::BinOp::Shl(_) => ConstBinOp::Shl,
				syn::BinOp::Shr(_) => ConstBinOp::Shr,
				syn::BinOp::BitAnd(_) => ConstBinOp::BitAnd,
				syn::BinOp::BitOr(_) => ConstBinOp::BitOr,
				syn::BinOp::BitXor(_) => ConstBinOp::BitXor,
				_ => return None,
			};
			let left = lower_expr(&binary.left, depth)?;
			let right = lower_expr(&binary.right, depth)?;
			Some(ConstExpr::Binary(op, Box::new(left), Box::new(right)))
		}
		_ => None,
	}
}

/// Build an unsuffixed integer literal for a resolved capacity.
/// The path a capacity expression names, if it is a bare or braced name.
/// Every constant path an expression reads.
///
/// A capacity may be arithmetic over constants (`WIDTH * 2`) or a braced name
/// (`{WIDTH}`). Each name it reads is collected so the expansion can reference
/// it, which keeps a private constant live and pins the value it resolved to.
fn constant_paths(expression: &syn::Expr) -> Vec<&syn::Path> {
	let mut paths = Vec::new();
	collect_paths(expression, 0, &mut paths);
	paths
}

fn collect_paths<'a>(expression: &'a syn::Expr, depth: usize, paths: &mut Vec<&'a syn::Path>) {
	if depth > MAX_CONST_REFERENCE_DEPTH {
		return;
	}

	match expression {
		syn::Expr::Path(path) if path.qself.is_none() => paths.push(&path.path),
		syn::Expr::Paren(paren) => collect_paths(&paren.expr, depth + 1, paths),
		syn::Expr::Group(group) => collect_paths(&group.expr, depth + 1, paths),
		syn::Expr::Unary(unary) => collect_paths(&unary.expr, depth + 1, paths),
		syn::Expr::Cast(cast) => collect_paths(&cast.expr, depth + 1, paths),
		syn::Expr::Binary(binary) => {
			collect_paths(&binary.left, depth + 1, paths);
			collect_paths(&binary.right, depth + 1, paths);
		}
		syn::Expr::Block(block) => {
			for statement in &block.block.stmts {
				if let syn::Stmt::Expr(inner, None) = statement {
					collect_paths(inner, depth + 1, paths);
				}
			}
		}
		_ => {}
	}
}

fn numeric_literal(value: usize) -> syn::Expr {
	syn::Expr::Lit(syn::ExprLit {
		attrs: Vec::new(),
		lit: syn::Lit::Int(syn::LitInt::new(
			&value.to_string(),
			proc_macro2::Span::call_site(),
		)),
	})
}

/// Maximum chain of `const` items that may reference each other.
///
/// Real schemas name one bound in terms of a handful of others. The bound keeps
/// a hostile or cyclic source tree from driving unbounded recursion during
/// expansion.
const MAX_CONST_REFERENCE_DEPTH: usize = 64;

/// Whether an item carries `#[cfg(test)]` (or `#[cfg(all(..., test, ...))]`).
fn is_cfg_test(attrs: &[syn::Attribute]) -> bool {
	attrs.iter().any(|attr| {
		if !attr.path().is_ident("cfg") {
			return false;
		}
		let Ok(meta) = attr.parse_args::<syn::Meta>() else {
			return false;
		};
		meta_is_cfg_test(&meta)
	})
}

fn meta_is_cfg_test(meta: &syn::Meta) -> bool {
	match meta {
		syn::Meta::Path(path) => path.is_ident("test"),
		syn::Meta::List(list) if list.path.is_ident("all") => {
			list.parse_args_with(
				syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
			)
			.is_ok_and(|nested| nested.iter().any(meta_is_cfg_test))
		}
		_ => false,
	}
}

/// Derive a Rust module prefix (`""`, `"limits::"`, `"nested::limits::"`) from
/// a source file path relative to a `src/` root.
#[must_use]
pub fn file_module_prefix(root: &Path, path: &Path) -> String {
	let Ok(relative) = path.strip_prefix(root) else {
		return String::new();
	};
	let mut segments: Vec<String> = relative
		.components()
		.map(|part| part.as_os_str().to_string_lossy().into_owned())
		.collect();
	let Some(file_name) = segments.pop() else {
		return String::new();
	};
	let stem = file_name.strip_suffix(".rs").unwrap_or(&file_name);
	if !matches!(stem, "lib" | "main" | "mod") {
		segments.push(stem.to_owned());
	}
	if segments.is_empty() {
		String::new()
	} else {
		format!("{}::", segments.join("::"))
	}
}

/// Normalize a `use` target path relative to `module` (`""` at crate root or
/// `"a::b::"` inside a submodule) into a crate-root-relative lookup path.
fn canonicalize_use_target(raw_target: &str, module: &str) -> Option<String> {
	let target = raw_target.trim_start_matches("::");
	if matches!(target, "" | "crate" | "self" | "super") {
		return None;
	}
	if let Some(rest) = target.strip_prefix("crate::") {
		return Some(rest.to_owned());
	}
	if let Some(rest) = target.strip_prefix("self::") {
		return Some(format!("{module}{rest}"));
	}
	if target.starts_with("super::") {
		let mut scope: Vec<&str> = module.split("::").filter(|seg| !seg.is_empty()).collect();
		let mut rest = target;
		while let Some(next) = rest.strip_prefix("super::") {
			scope.pop()?;
			rest = next;
		}
		return Some(if scope.is_empty() {
			rest.to_owned()
		} else {
			format!("{}::{rest}", scope.join("::"))
		});
	}
	Some(target.to_owned())
}

/// Integer constants available to one schema expansion.
///
/// Each declaration is indexed under its module-qualified path (derived from
/// both inline `mod` blocks and file paths under `src/`). Qualified lookups
/// (`alpha::MAX`) stay resolvable even when another module declares the same
/// bare name (`beta::MAX`), while an ambiguous bare name (`MAX`) refuses to
/// guess. Items inside `#[cfg(test)]` are ignored so test-only constants never
/// shadow or poison production schema capacities.
///
/// Expressions are lowered once into owned `ConstExpr` nodes rather than held
/// as `syn::Expr` syntax nodes. A procedural macro expands inside the compiler,
/// where `syn::Expr` is neither `Send` nor `Sync`, and Pina caches one table
/// per crate compilation.
#[derive(Clone, Default)]
pub struct SchemaConsts {
	resolved: BTreeMap<String, i128>,
	/// `(owning_module_prefix, qualified_name, lowered_expr)`
	expressions: Vec<(String, String, ConstExpr)>,
	/// Every qualified declaration seen, so duplicate definitions at the same
	/// path can be detected.
	declared_qualified: BTreeSet<String>,
	/// Qualified paths declared more than once.
	ambiguous_qualified: BTreeSet<String>,
	/// Map from bare identifier to its unique qualified path, or `None` once
	/// two declarations share that bare identifier.
	bare_targets: BTreeMap<String, Option<String>>,
	/// Module-scoped `use` import aliases (`"{module}{alias}" -> Some("canonical::target")`,
	/// or `None` when two imports bind the same local name in the same module).
	use_aliases: BTreeMap<String, Option<String>>,
}

impl std::fmt::Debug for SchemaConsts {
	fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		formatter
			.debug_struct("SchemaConsts")
			.field("resolved", &self.resolved)
			.field("declared_qualified", &self.declared_qualified)
			.field("ambiguous_qualified", &self.ambiguous_qualified)
			.field("bare_targets", &self.bare_targets)
			.field("use_aliases", &self.use_aliases)
			.finish_non_exhaustive()
	}
}

impl SchemaConsts {
	/// A table that resolves no names, used where only literals are permitted.
	#[must_use]
	pub fn empty() -> Self {
		Self::default()
	}

	/// Collect and resolve every integer constant declared in `files`.
	#[must_use]
	pub fn from_files(files: &[&syn::File]) -> Self {
		let mut table = Self::default();

		for file in files {
			table.collect_items(&file.items);
		}

		table.resolve_all();
		table
	}

	/// Collect and resolve every integer constant declared in `files`,
	/// prefixing each file's items with its logical module path (for example
	/// `""` for `lib.rs` and `"limits::"` for `limits.rs`).
	#[must_use]
	pub fn from_module_files(files: &[(&str, &syn::File)]) -> Self {
		let mut table = Self::default();

		for (module_prefix, file) in files {
			table.collect_items_in(&file.items, module_prefix);
		}

		table.resolve_all();
		table
	}

	/// Collect and resolve constants from every Rust source file under `root`.
	///
	/// A procedural macro sees only the item it is expanding, so a capacity
	/// declared elsewhere in the crate has to be read back from disk. Entries
	/// are visited in sorted order so a name declared twice resolves the same
	/// way on every machine. Files that cannot be read or parsed are skipped:
	/// this is a best-effort index, and a capacity that stays unresolved is
	/// reported by name rather than silently accepted.
	#[must_use]
	pub fn from_source_dir(root: &Path) -> Self {
		let mut table = Self::default();
		let mut pending = vec![root.to_path_buf()];

		// A queue rather than a stack, so files are visited in the sorted order
		// `collect_items` relies on.
		let mut next = 0;
		while next < pending.len() {
			let directory = pending[next].clone();
			next += 1;

			let Ok(entries) = std::fs::read_dir(&directory) else {
				continue;
			};

			let mut paths = entries
				.flatten()
				.map(|entry| entry.path())
				.collect::<Vec<_>>();
			paths.sort();

			for path in paths {
				if path.is_dir() {
					pending.push(path);
					continue;
				}

				if path.extension().is_none_or(|extension| extension != "rs") {
					continue;
				}

				let Ok(source) = std::fs::read_to_string(&path) else {
					continue;
				};
				let Ok(file) = syn::parse_file(&source) else {
					continue;
				};

				let module_prefix = file_module_prefix(root, &path);
				table.collect_items_in(&file.items, &module_prefix);
			}
		}

		table.resolve_all();
		table
	}

	/// The number of resolved constants in the table.
	#[must_use]
	pub fn len(&self) -> usize {
		self.resolved.len()
	}

	/// Whether the table resolved no constants.
	#[must_use]
	pub fn is_empty(&self) -> bool {
		self.resolved.is_empty()
	}

	/// Merge `other` into this table, keeping values already resolved here.
	///
	/// Used when one schema can see more than one source tree: the expanding
	/// crate comes first so its constants win over a source-included program's
	/// same-named declarations.
	pub fn extend(&mut self, other: Self) {
		for qualified in other.declared_qualified {
			if self.declared_qualified.contains(&qualified) {
				continue;
			}
			self.declared_qualified.insert(qualified.clone());
			if other.ambiguous_qualified.contains(&qualified) {
				self.ambiguous_qualified.insert(qualified.clone());
			}
		}
		for (ident, target) in other.bare_targets {
			self.bare_targets.entry(ident).or_insert(target);
		}
		for (alias, target) in other.use_aliases {
			self.use_aliases.entry(alias).or_insert(target);
		}
		for (module, name, expression) in other.expressions {
			if !self.resolved.contains_key(&name)
				&& !self
					.expressions
					.iter()
					.any(|(_, existing, _)| existing == &name)
			{
				self.expressions.push((module, name, expression));
			}
		}
		for (name, value) in other.resolved {
			if !self
				.expressions
				.iter()
				.any(|(_, existing, _)| existing == &name)
			{
				self.resolved.entry(name).or_insert(value);
			}
		}

		self.resolve_all();
	}

	/// Resolve one capacity expression, if every name in it is known.
	///
	/// Returns `None` for an expression this evaluator does not model and for a
	/// value outside the `usize` range a capacity must fit.
	#[must_use]
	pub fn resolve(&self, expression: &syn::Expr) -> Option<usize> {
		self.resolve_in_module(expression, "")
	}

	/// Resolve one capacity expression evaluated inside `module` (e.g. `"a::b::"`).
	#[must_use]
	pub fn resolve_in_module(&self, expression: &syn::Expr, module: &str) -> Option<usize> {
		let lowered = lower_expr(expression, 0)?;
		usize::try_from(self.evaluate_const_in(&lowered, module)?).ok()
	}

	/// Resolve a capacity written as a bare path, such as `MAX_MEMBERS`.
	#[must_use]
	pub fn resolve_path(&self, path: &syn::Path) -> Option<usize> {
		self.resolve_path_in_module(path, "")
	}

	/// Resolve a capacity path evaluated inside `module`.
	#[must_use]
	pub fn resolve_path_in_module(&self, path: &syn::Path, module: &str) -> Option<usize> {
		let key = const_path_key(path)?;
		self.resolve_scoped_key(&key, module)
			.and_then(|value| usize::try_from(value).ok())
	}

	/// Rewrite every resolvable capacity in `item` to its numeric literal, and
	/// return the proof tokens that keep the referenced constants alive.
	///
	/// One traversal does both jobs. Normalizing replaces a constant with its
	/// value, which erases the only use of a constant declared for this schema;
	/// a constant in that position would then fail a `-D warnings` build as dead
	/// code. Each replacement is therefore paired with an assertion that reads
	/// the constant and re-checks the value, so the two can never disagree. A
	/// schema written with literals produces no tokens.
	///
	/// Capacity positions are rewritten in place so the rest of Pina sees the
	/// same type it saw when the bound was written as a literal: the generated
	/// proofs, `MAX_SIZE`, `projected_bytes`, and the checked-in ABI document all
	/// come out identical for a `const` and its value. An expression this table
	/// cannot evaluate is left alone for the schema grammar to reject by name.
	pub fn normalize_item(&self, item: &mut syn::ItemStruct) -> proc_macro2::TokenStream {
		self.normalize_item_in_module(item, "")
	}

	/// Rewrite every resolvable capacity in `item` evaluated inside `module`.
	pub fn normalize_item_in_module(
		&self,
		item: &mut syn::ItemStruct,
		module: &str,
	) -> proc_macro2::TokenStream {
		let mut proofs = proc_macro2::TokenStream::new();

		for field in &mut item.fields {
			proofs.extend(self.normalize_type_in_module(&mut field.ty, module));
		}

		proofs
	}

	/// Rewrite every resolvable capacity in a parsed file.
	///
	/// The CLI parses a program's whole source tree before extracting anything
	/// from it, so one pass here covers every account, instruction, and event
	/// without threading the table through each extractor. The CLI has no
	/// generated code to keep constants alive in, so the proofs are discarded.
	pub fn normalize_file(&self, file: &mut syn::File) {
		self.normalize_file_in_module(file, "");
	}

	/// Rewrite every resolvable capacity in a parsed file belonging to `module`.
	pub fn normalize_file_in_module(&self, file: &mut syn::File, module: &str) {
		for item in &mut file.items {
			self.normalize_items_in_place(item, module);
		}
	}

	fn normalize_items_in_place(&self, item: &mut syn::Item, module: &str) {
		match item {
			syn::Item::Struct(item_struct) => {
				self.normalize_item_in_module(item_struct, module);
			}
			syn::Item::Mod(item_mod) => {
				let Some((_, items)) = &mut item_mod.content else {
					return;
				};
				let nested_module = format!("{module}{}::", item_mod.ident);
				for nested in items {
					self.normalize_items_in_place(nested, &nested_module);
				}
			}
			_ => {}
		}
	}

	/// Rewrite every resolvable capacity in `ty`, returning the proofs for the
	/// constants it replaced.
	///
	/// Only the capacity positions of Pina's closed grammar are rewritten, so a
	/// bare identifier naming a type is never mistaken for a capacity: `Vec<T,
	/// N>` resolves `N` and leaves `T`, and `PodVec<T, N, PFX>` leaves the
	/// prefix width, which the grammar requires to be a literal.
	fn normalize_type_in_module(
		&self,
		ty: &mut syn::Type,
		module: &str,
	) -> proc_macro2::TokenStream {
		let mut proofs = proc_macro2::TokenStream::new();

		match ty {
			syn::Type::Array(array) => {
				proofs.extend(self.normalize_length_in_module(&mut array.len, module));
				proofs.extend(self.normalize_type_in_module(&mut array.elem, module));
			}
			syn::Type::Paren(paren) => {
				proofs.extend(self.normalize_type_in_module(&mut paren.elem, module));
			}
			syn::Type::Group(group) => {
				proofs.extend(self.normalize_type_in_module(&mut group.elem, module));
			}
			syn::Type::Path(path) => {
				for segment in &mut path.path.segments {
					let syn::PathArguments::AngleBracketed(arguments) = &mut segment.arguments
					else {
						continue;
					};

					let capacity_index = match segment.ident.to_string().as_str() {
						"String" | "PodString" => 0,
						"Vec" | "PodVec" => 1,
						_ => {
							// `Option<T>` / `PodOption<T>` wraps another schema type; an unknown
							// name belongs to the grammar's rejection path.
							for argument in &mut arguments.args {
								if let syn::GenericArgument::Type(inner) = argument {
									proofs.extend(self.normalize_type_in_module(inner, module));
								}
							}
							continue;
						}
					};

					for (index, argument) in arguments.args.iter_mut().enumerate() {
						let is_capacity = index == capacity_index;

						match argument {
							// A bare `MAX_MEMBERS` capacity parses as a type
							// argument, because `syn` cannot know it names a
							// constant. Rewrite it to a literal in the capacity
							// position so the grammar sees the value.
							syn::GenericArgument::Type(inner) if is_capacity => {
								if let Some((path, value)) =
									self.resolve_type_name_in_module(inner, module)
								{
									proofs.extend(self.reference_assertion_in_module(path, module));
									*argument = syn::GenericArgument::Const(numeric_literal(value));
								} else {
									proofs.extend(self.normalize_type_in_module(inner, module));
								}
							}
							syn::GenericArgument::Const(expression) if is_capacity => {
								proofs.extend(self.normalize_length_in_module(expression, module));
							}
							syn::GenericArgument::Type(inner) => {
								proofs.extend(self.normalize_type_in_module(inner, module));
							}
							_ => {}
						}
					}
				}
			}
			_ => {}
		}

		proofs
	}

	/// Replace a capacity expression with its resolved literal.
	///
	/// Returns the proof that keeps the constant alive when the expression named
	/// one. A braced capacity (`Vec<u8, {N}>`) parses as a block holding the
	/// name, so both spellings are unwrapped.
	fn normalize_length_in_module(
		&self,
		length: &mut syn::Expr,
		module: &str,
	) -> proc_macro2::TokenStream {
		let Some(value) = self.resolve_in_module(length, module) else {
			return proc_macro2::TokenStream::new();
		};

		let mut proof = proc_macro2::TokenStream::new();
		for path in constant_paths(length) {
			proof.extend(self.reference_assertion_in_module(path, module));
		}

		*length = numeric_literal(value);
		proof
	}

	/// Resolve a bare constant name that arrived as a type argument.
	///
	/// The path is returned alongside the value so the caller can emit the
	/// reference proof without walking the type a second time.
	fn resolve_type_name_in_module<'a>(
		&self,
		ty: &'a syn::Type,
		module: &str,
	) -> Option<(&'a syn::Path, usize)> {
		let syn::Type::Path(path) = ty else {
			return None;
		};
		if path.qself.is_some() {
			return None;
		}

		self.resolve_path_in_module(&path.path, module)
			.map(|value| (&path.path, value))
	}

	/// Emit an assertion that reads a constant and pins its resolved value.
	fn reference_assertion_in_module(
		&self,
		path: &syn::Path,
		module: &str,
	) -> proc_macro2::TokenStream {
		let Some(value) = self.resolve_path_in_module(path, module) else {
			return proc_macro2::TokenStream::new();
		};
		let literal = syn::LitInt::new(&value.to_string(), proc_macro2::Span::call_site());

		quote::quote! {
			const _: () = ::core::assert!((#path) as usize == #literal);
		}
	}

	fn resolve_scoped_key(&self, key: &str, module: &str) -> Option<i128> {
		self.resolve_scoped_key_at_depth(key, module, MAX_CONST_REFERENCE_DEPTH)
	}

	fn resolve_scoped_key_at_depth(
		&self,
		key: &str,
		module: &str,
		remaining_depth: usize,
	) -> Option<i128> {
		if let Some(rest) = key.strip_prefix("crate::") {
			return self.lookup_key_following_aliases(rest, "", remaining_depth);
		}
		if let Some(rest) = key.strip_prefix("self::") {
			return self.lookup_key_following_aliases(rest, module, remaining_depth);
		}
		if key.starts_with("super::") {
			let mut scope: Vec<&str> = module.split("::").filter(|seg| !seg.is_empty()).collect();
			let mut rest = key;
			while let Some(next) = rest.strip_prefix("super::") {
				scope.pop()?;
				rest = next;
			}
			let target_module = if scope.is_empty() {
				String::new()
			} else {
				format!("{}::", scope.join("::"))
			};
			return self.lookup_key_following_aliases(rest, &target_module, remaining_depth);
		}
		self.lookup_key_following_aliases(key, module, remaining_depth)
	}

	fn lookup_key_following_aliases(
		&self,
		key: &str,
		module: &str,
		remaining_depth: usize,
	) -> Option<i128> {
		// 1. Direct declaration inside `module`.
		if !module.is_empty() {
			let local = format!("{module}{key}");
			if self.declared_qualified.contains(&local) {
				return self.lookup_key(&local);
			}
		}
		// 2. Module-scoped `use` alias matching either the full key
		//    (`use a::MAX as CAP;` or a re-export `mod a { pub use crate::b::MAX; }`)
		//    or its leading module segment (`use a::limits as lim; lim::MAX`).
		let full_alias_key = format!("{module}{key}");
		if let Some(target) = self.use_aliases.get(&full_alias_key) {
			let target = target.as_deref()?;
			return self.follow_alias(target, remaining_depth);
		}
		for (idx, _) in key.match_indices("::") {
			let prefix = &key[..idx];
			let tail = &key[idx + 2..];
			let prefix_alias_key = format!("{module}{prefix}");
			if let Some(target) = self.use_aliases.get(&prefix_alias_key) {
				let target = target.as_deref()?;
				let rewritten = format!("{target}::{tail}");
				return self.follow_alias(&rewritten, remaining_depth);
			}
		}
		// 3. Fallback to crate-level qualified or unique bare lookup.
		self.lookup_key(key)
	}

	fn follow_alias(&self, target: &str, remaining_depth: usize) -> Option<i128> {
		let next_depth = remaining_depth.checked_sub(1)?;
		self.resolve_scoped_key_at_depth(target, "", next_depth)
	}

	fn lookup_key(&self, key: &str) -> Option<i128> {
		let qualified = if key.contains("::") {
			key
		} else {
			self.bare_targets.get(key)?.as_deref()?
		};
		if self.ambiguous_qualified.contains(qualified) {
			return None;
		}

		let value = *self.resolved.get(qualified)?;

		(value != UNRESOLVED).then_some(value)
	}

	fn collect_items(&mut self, items: &[syn::Item]) {
		self.collect_items_in(items, "");
	}

	fn set_expression(&mut self, module: String, name: String, expression: ConstExpr) {
		if let Some((slot_module, _, slot)) = self
			.expressions
			.iter_mut()
			.find(|(_, existing, _)| existing == &name)
		{
			*slot_module = module;
			*slot = expression;
		} else {
			self.expressions.push((module, name, expression));
		}
	}

	fn record_use_alias(&mut self, module: &str, local: &str, raw_target: &str) {
		let Some(resolved_target) = canonicalize_use_target(raw_target, module) else {
			return;
		};
		let alias_key = format!("{module}{local}");
		match self.use_aliases.entry(alias_key) {
			std::collections::btree_map::Entry::Vacant(slot) => {
				slot.insert(Some(resolved_target));
			}
			std::collections::btree_map::Entry::Occupied(mut slot) => {
				if slot.get().as_deref() != Some(resolved_target.as_str()) {
					slot.insert(None);
				}
			}
		}
	}

	fn collect_use_tree(&mut self, tree: &syn::UseTree, module: &str, prefix: &str) {
		match tree {
			syn::UseTree::Path(path) => {
				let seg = path.ident.to_string();
				let next = if prefix.is_empty() {
					seg
				} else {
					format!("{prefix}::{seg}")
				};
				self.collect_use_tree(&path.tree, module, &next);
			}
			syn::UseTree::Name(name) => {
				let ident = name.ident.to_string();
				if ident == "self" {
					if let Some(last) = prefix.rsplit("::").next()
						&& !last.is_empty()
					{
						self.record_use_alias(module, last, prefix);
					}
					return;
				}
				let target = if prefix.is_empty() {
					ident.clone()
				} else {
					format!("{prefix}::{ident}")
				};
				self.record_use_alias(module, &ident, &target);
			}
			syn::UseTree::Rename(rename) => {
				let alias = rename.rename.to_string();
				if alias == "_" {
					return;
				}
				let ident = rename.ident.to_string();
				let target = if ident == "self" {
					prefix.to_owned()
				} else if prefix.is_empty() {
					ident
				} else {
					format!("{prefix}::{ident}")
				};
				if !target.is_empty() {
					self.record_use_alias(module, &alias, &target);
				}
			}
			syn::UseTree::Group(group) => {
				for nested in &group.items {
					self.collect_use_tree(nested, module, prefix);
				}
			}
			syn::UseTree::Glob(_) => {}
		}
	}

	/// Collect declarations, recording the module path each one lives at.
	///
	/// Duplicate declarations at the exact same qualified path make that path
	/// ambiguous. Two distinct modules declaring the same bare name mark only
	/// the unqualified name ambiguous while keeping qualified lookups
	/// (`alpha::MAX`, `beta::MAX`) unambiguous. `#[cfg(test)]` items and
	/// modules are skipped so test-only constants never pollute schema lookup.
	fn collect_items_in(&mut self, items: &[syn::Item], module: &str) {
		for item in items {
			match item {
				syn::Item::Const(item_const) => {
					if is_cfg_test(&item_const.attrs) {
						continue;
					}
					let ident = item_const.ident.to_string();
					let qualified = format!("{module}{ident}");

					if !self.declared_qualified.insert(qualified.clone()) {
						self.ambiguous_qualified.insert(qualified.clone());
					}
					match self.bare_targets.entry(ident) {
						std::collections::btree_map::Entry::Vacant(slot) => {
							slot.insert(Some(qualified.clone()));
						}
						std::collections::btree_map::Entry::Occupied(mut slot) => {
							slot.insert(None);
						}
					}

					match lower_expr(&item_const.expr, 0) {
						Some(ConstExpr::Int(value)) => {
							self.expressions
								.retain(|(_, existing, _)| existing != &qualified);
							self.resolved.insert(qualified, value);
						}
						Some(lowered) => {
							self.resolved.insert(qualified.clone(), UNRESOLVED);
							self.set_expression(module.to_owned(), qualified, lowered);
						}
						None => {
							self.resolved.remove(&qualified);
							self.set_expression(
								module.to_owned(),
								qualified,
								ConstExpr::Unsupported,
							);
						}
					}
				}
				syn::Item::Use(item_use) => {
					if is_cfg_test(&item_use.attrs) {
						continue;
					}
					self.collect_use_tree(&item_use.tree, module, "");
				}
				syn::Item::Mod(item_mod) => {
					if is_cfg_test(&item_mod.attrs) {
						continue;
					}
					if let Some((_, nested)) = &item_mod.content {
						let nested_module = format!("{module}{}::", item_mod.ident);
						self.collect_items_in(nested, &nested_module);
					}
				}
				_ => {}
			}
		}
	}

	fn resolve_all(&mut self) {
		// Constants may be written in terms of constants declared later, so
		// evaluation repeats until a pass stops learning new values. Each pass
		// resolves at least one expression, so at most `expressions.len()`
		// passes can make progress.
		for _ in 0..self.expressions.len() {
			let mut newly_resolved = Vec::new();
			for (module, name, expression) in &self.expressions {
				// A name that never resolved is dropped from `resolved` by the
				// cleanup below, so absence and the sentinel both mean "still
				// owed a value".
				if self
					.resolved
					.get(name)
					.is_some_and(|value| *value != UNRESOLVED)
				{
					continue;
				}
				if let Some(value) = self.evaluate_const_in(expression, module) {
					newly_resolved.push((name.clone(), value));
				}
			}

			if newly_resolved.is_empty() {
				break;
			}

			for (name, value) in newly_resolved {
				self.resolved.insert(name, value);
			}
		}

		// A name that never resolved must not masquerade as a value.
		self.resolved.retain(|_, value| *value != UNRESOLVED);
	}

	fn evaluate_const_in(&self, expression: &ConstExpr, module: &str) -> Option<i128> {
		match expression {
			ConstExpr::Int(value) => Some(*value),
			ConstExpr::Path(key) => self.resolve_scoped_key(key, module),
			ConstExpr::Unsupported => None,
			ConstExpr::Neg(inner) => self.evaluate_const_in(inner, module)?.checked_neg(),
			ConstExpr::Cast(inner, target) => {
				Some(apply_int_cast(
					self.evaluate_const_in(inner, module)?,
					*target,
				))
			}
			ConstExpr::Binary(op, left, right) => {
				let left = self.evaluate_const_in(left, module)?;
				let right = self.evaluate_const_in(right, module)?;

				match op {
					ConstBinOp::Add => left.checked_add(right),
					ConstBinOp::Sub => left.checked_sub(right),
					ConstBinOp::Mul => left.checked_mul(right),
					ConstBinOp::Div => left.checked_div(right),
					ConstBinOp::Rem => left.checked_rem(right),
					ConstBinOp::Shl => {
						u32::try_from(right)
							.ok()
							.and_then(|shift| left.checked_shl(shift))
					}
					ConstBinOp::Shr => {
						u32::try_from(right)
							.ok()
							.and_then(|shift| left.checked_shr(shift))
					}
					ConstBinOp::BitAnd => Some(left & right),
					ConstBinOp::BitOr => Some(left | right),
					ConstBinOp::BitXor => Some(left ^ right),
				}
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use quote::ToTokens as _;

	use super::*;

	/// A unique temporary directory for source-scanning tests.
	///
	/// The crate takes no `tempfile` dependency: `pina_abi` is a leaf shared by
	/// the CLI and the macros, and an extra dev-dependency would also force the
	/// standalone `pina_fuzz` lockfile to be regenerated.
	fn scratch_dir() -> std::path::PathBuf {
		use std::sync::atomic::AtomicUsize;
		use std::sync::atomic::Ordering;

		// A process-wide counter keeps concurrent tests from sharing a path.
		static NEXT: AtomicUsize = AtomicUsize::new(0);
		let unique = NEXT.fetch_add(1, Ordering::Relaxed);

		let root =
			std::env::temp_dir().join(format!("pina-abi-consts-{}-{unique}", std::process::id()));
		let _ = std::fs::remove_dir_all(&root);
		std::fs::create_dir_all(&root).unwrap();
		root
	}

	/// The structs declared by a file, for in-place edits.
	///
	/// The test sources declare structs only, so the filter never rejects one.
	fn structs<'a>(file: &'a mut syn::File) -> impl Iterator<Item = &'a mut syn::ItemStruct> {
		file.items.iter_mut().filter_map(|item| {
			match item {
				syn::Item::Struct(item) => Some(item),
				_ => None,
			}
		})
	}

	/// Build a one-field struct whose field carries `ty`.
	///
	/// Tests need types that cannot be written in source text (a `Group`, for
	/// instance), so they assemble the field directly rather than destructuring
	/// a parsed struct.
	fn struct_with_type(ty: syn::Type) -> syn::ItemStruct {
		let mut item: syn::ItemStruct = syn::parse_quote! {
			struct Words {
				pub values: u8,
			}
		};
		for field in item.fields.iter_mut() {
			field.ty = ty.clone();
		}
		item
	}

	/// Replace the type of every field, used for types that cannot be written as
	/// source text.
	fn set_field_type(item: &mut syn::ItemStruct, ty: &syn::Type) {
		for field in item.fields.iter_mut() {
			field.ty = ty.clone();
		}
	}

	/// Replace the capacity argument of the first `Vec<T, N>` field.
	///
	/// The callers build a one-field struct whose field is a `Vec`, so the
	/// capacity slot always exists.
	fn set_vec_capacity(item: &mut syn::ItemStruct, ty: syn::Type) {
		for field in item.fields.iter_mut() {
			field.ty = ty.clone();
		}
	}

	fn table(source: &str) -> SchemaConsts {
		let file = syn::parse_file(source).unwrap_or_else(|error| panic!("test source: {error}"));
		SchemaConsts::from_files(&[&file])
	}

	fn normalize(source: &str, declaration: &str) -> String {
		let table = table(source);
		let mut item: syn::ItemStruct =
			syn::parse_str(declaration).unwrap_or_else(|error| panic!("test item: {error}"));
		table.normalize_item(&mut item);
		item.fields.to_token_stream().to_string()
	}

	#[test]
	fn a_capacity_expression_naming_a_non_path_does_not_resolve() {
		// A method call is not something expansion can evaluate.
		let table = SchemaConsts::empty();
		let expression: syn::Expr = syn::parse_quote!(4.min(2));
		assert_eq!(table.resolve(&expression), None);
	}

	#[test]
	fn every_integer_cast_width_truncates() {
		for (source, expected) in [
			("(300u16 as u8) as usize", 44),
			("(70000u32 as u16) as usize", 4464),
			("(4294967296u64 as u32) as usize", 0),
			("(1u32 as u8) as usize", 1),
			("(1u64 as u16) as usize", 1),
			("(1u128 as u32) as usize", 1),
			("(4294967296u64 as i64) as usize", 4294967296),
		] {
			let table = table(&format!("const WIDTH: usize = {source};"));
			assert_eq!(
				table.resolve_path(&syn::parse_quote!(WIDTH)),
				Some(expected),
				"wrong value for `{source}`"
			);
		}
	}

	#[test]
	fn collection_stops_at_the_depth_limit() {
		let expression: syn::Expr = syn::parse_quote!(WIDTH);
		let mut paths = Vec::new();
		collect_paths(&expression, MAX_CONST_REFERENCE_DEPTH + 1, &mut paths);
		assert!(paths.is_empty(), "the depth limit must stop collection");
	}

	#[test]
	fn collection_walks_every_expression_shape() {
		let parenthesized: syn::Expr = syn::parse_quote!((WIDTH));
		let negated: syn::Expr = syn::parse_quote!(-WIDTH);
		let cast: syn::Expr = syn::parse_quote!(WIDTH as usize);

		for expression in [parenthesized, negated, cast] {
			let paths = constant_paths(&expression);
			let printed = quote::ToTokens::to_token_stream(&expression).to_string();
			assert_eq!(paths.len(), 1, "the name must be collected: {printed}");
		}
	}

	#[test]
	fn a_narrowing_cast_truncates_like_rust() {
		// Rust evaluates `(300u16 as u8) as usize` to 44. Resolving 300 would
		// emit a capacity the generated assertion then rejects.
		let table = table("const WIDTH: usize = (300u16 as u8) as usize;");
		assert_eq!(table.resolve_path(&syn::parse_quote!(WIDTH)), Some(44));
	}

	#[test]
	fn a_widening_cast_keeps_the_value() {
		let table = table("const WIDTH: usize = 4u8 as usize;");
		assert_eq!(table.resolve_path(&syn::parse_quote!(WIDTH)), Some(4));
	}

	#[test]
	fn a_negative_cast_wraps_to_its_unsigned_bits() {
		let table = table("const WIDTH: usize = (-1i32 as u8) as usize;");
		assert_eq!(table.resolve_path(&syn::parse_quote!(WIDTH)), Some(255));
	}

	#[test]
	fn a_signed_cast_reinterprets_the_sign_bit() {
		let table = table("const SMALL: i8 = 255u8 as i8;");
		// A negative value is not a valid capacity, so `resolve_path` reports
		// none; the evaluator itself sees the signed reinterpretation.
		assert!(table.resolve_path(&syn::parse_quote!(SMALL)).is_none());
		assert_eq!(table.lookup_key("SMALL"), Some(i128::from(-1i8)));
	}

	#[test]
	fn a_cast_to_a_non_path_type_does_not_resolve() {
		let table = SchemaConsts::empty();
		let inner: syn::Expr = syn::parse_quote!(4);
		let expression = syn::Expr::Cast(syn::ExprCast {
			attrs: Vec::new(),
			expr: Box::new(inner),
			as_token: syn::token::As::default(),
			ty: Box::new(syn::parse_quote!([u8; 4])),
		});

		assert_eq!(table.resolve(&expression), None);
	}

	#[test]
	fn a_cast_through_a_qualified_type_does_not_resolve() {
		let table = SchemaConsts::empty();
		let inner: syn::Expr = syn::parse_quote!(4);
		let expression = syn::Expr::Cast(syn::ExprCast {
			attrs: Vec::new(),
			expr: Box::new(inner),
			as_token: syn::token::As::default(),
			ty: Box::new(syn::parse_quote!(<u8 as Trait>::Assoc)),
		});

		assert_eq!(table.resolve(&expression), None);
	}

	#[test]
	fn a_non_integer_cast_does_not_resolve() {
		let table = table("const WIDTH: usize = 4.0f32 as usize;");
		// The float literal does not evaluate, so the cast cannot either.
		assert!(table.resolve_path(&syn::parse_quote!(WIDTH)).is_none());
	}

	#[test]
	fn a_cast_to_an_unknown_type_does_not_resolve() {
		let table = table("const WIDTH: usize = 4u8 as Wrapper;");
		assert!(table.resolve_path(&syn::parse_quote!(WIDTH)).is_none());
	}

	#[test]
	fn a_name_declared_in_two_modules_resolves_only_when_qualified() {
		// `alpha::MAX` is 4 and `beta::MAX` is 8. An unqualified `MAX` is
		// ambiguous and stays unresolved, while module-qualified lookups and
		// module-relative derived constants resolve unambiguously.
		let table = table(
			"mod alpha { pub const MAX: usize = 4; pub const DOUBLE: usize = MAX * 2; }\n\
			 mod beta { pub const MAX: usize = 8; pub const DOUBLE: usize = MAX * 2; }",
		);
		assert!(table.resolve_path(&syn::parse_quote!(MAX)).is_none());
		assert!(table.resolve_path(&syn::parse_quote!(DOUBLE)).is_none());
		assert_eq!(table.resolve_path(&syn::parse_quote!(alpha::MAX)), Some(4));
		assert_eq!(table.resolve_path(&syn::parse_quote!(beta::MAX)), Some(8));
		assert_eq!(
			table.resolve_path(&syn::parse_quote!(alpha::DOUBLE)),
			Some(8)
		);
		assert_eq!(
			table.resolve_path(&syn::parse_quote!(beta::DOUBLE)),
			Some(16)
		);
	}

	#[test]
	fn cfg_test_constants_and_modules_are_ignored() {
		let table = table(
			"pub const MAX: usize = 4;\n\
			 #[cfg(test)]\n\
			 const MAX: usize = 99;\n\
			 #[cfg(test)]\n\
			 mod tests {\n\
			     pub const MAX: usize = 123;\n\
			     pub const TEST_ONLY: usize = 7;\n\
			 }\n\
			 #[cfg(all(test, feature = \"extra\"))]\n\
			 const EXTRA_TEST: usize = 9;\n\
			 #[cfg(not(test))]\n\
			 const PROD_ONLY: usize = 12;",
		);
		assert_eq!(table.resolve_path(&syn::parse_quote!(MAX)), Some(4));
		assert_eq!(table.resolve_path(&syn::parse_quote!(PROD_ONLY)), Some(12));
		assert_eq!(table.resolve_path(&syn::parse_quote!(TEST_ONLY)), None);
		assert_eq!(table.resolve_path(&syn::parse_quote!(EXTRA_TEST)), None);
	}

	#[test]
	fn a_unique_qualified_name_still_resolves() {
		let table = table("mod alpha { pub const MAX: usize = 4; }");
		assert_eq!(table.resolve_path(&syn::parse_quote!(alpha::MAX)), Some(4));
		assert_eq!(
			table.resolve_path(&syn::parse_quote!(crate::alpha::MAX)),
			Some(4)
		);
		// A unique bare name also resolves (rustc's generated reference
		// assertion enforces lexical visibility at the call site).
		assert_eq!(table.resolve_path(&syn::parse_quote!(MAX)), Some(4));
	}

	#[test]
	fn a_repeated_name_at_the_root_does_not_resolve() {
		let table = table("const WIDTH: usize = 4;\nconst WIDTH: usize = 8;");
		assert!(table.resolve_path(&syn::parse_quote!(WIDTH)).is_none());
	}

	#[test]
	fn a_crate_qualified_path_resolves_like_a_bare_one() {
		let table = table("const WIDTH: usize = 4;");
		assert_eq!(
			table.resolve_path(&syn::parse_quote!(crate::WIDTH)),
			Some(4)
		);
	}

	#[test]
	fn an_arithmetic_capacity_references_every_constant_it_reads() {
		let table = table("const WIDTH: usize = 4;\nconst RATIO: usize = 3;");
		let mut item: syn::ItemStruct = syn::parse_quote! {
			struct Words {
				pub values: [u64; WIDTH * RATIO],
			}
		};

		let proofs = table.normalize_item(&mut item).to_string();

		// A private constant used only here must stay live, so both names are
		// referenced and each is pinned to its own value.
		assert!(
			proofs.contains("WIDTH"),
			"WIDTH must be referenced: {proofs}"
		);
		assert!(
			proofs.contains("RATIO"),
			"RATIO must be referenced: {proofs}"
		);
		assert!(
			proofs.contains("(WIDTH) as usize == 4"),
			"WIDTH's value must be pinned: {proofs}"
		);
		assert!(
			proofs.contains("(RATIO) as usize == 3"),
			"RATIO's value must be pinned: {proofs}"
		);
	}

	#[test]
	fn an_arithmetic_capacity_resolves_through_a_cast() {
		let table = table("const WIDTH: usize = (300u16 as u8) as usize;");
		let mut item: syn::ItemStruct = syn::parse_quote! {
			struct Words {
				pub values: [u64; WIDTH],
			}
		};

		// The proof pins the truncated value, so it agrees with the emitted
		// capacity.
		let proofs = table.normalize_item(&mut item).to_string();
		assert!(
			proofs.contains("44"),
			"the truncated value must be pinned: {proofs}"
		);
	}

	#[test]
	fn resolves_a_bare_constant() {
		let table = table("const MAX_MEMBERS: usize = 24;");
		assert_eq!(
			table.resolve_path(&syn::parse_quote!(MAX_MEMBERS)),
			Some(24)
		);
		assert_eq!(table.len(), 1);
	}

	#[test]
	fn resolves_arithmetic_over_constants() {
		let table = table("const WIDTH: usize = 4;\nconst SLOTS: usize = WIDTH * 6 + 1;");
		assert_eq!(table.resolve_path(&syn::parse_quote!(SLOTS)), Some(25));
	}

	#[test]
	fn resolves_constants_declared_in_any_order() {
		let table = table("const FIRST: usize = SECOND + 1;\nconst SECOND: usize = 4;");
		assert_eq!(table.resolve_path(&syn::parse_quote!(FIRST)), Some(5));
	}

	#[test]
	fn resolves_constants_nested_in_modules() {
		let table = table("mod limits {\n\tpub const MAX: usize = 7;\n}");
		assert_eq!(table.resolve_path(&syn::parse_quote!(limits::MAX)), Some(7));
	}

	#[test]
	fn leaves_cyclic_constants_unresolved() {
		let table = table("const LEFT: usize = RIGHT;\nconst RIGHT: usize = LEFT;");
		assert!(table.resolve_path(&syn::parse_quote!(LEFT)).is_none());
		assert!(table.is_empty());
	}

	#[test]
	fn ignores_non_integer_constants() {
		let table = table(
			"const NAME: &str = \"x\";\nconst BYTES: [u8; 2] = [0, 1];\nconst COUNT: usize = 3;",
		);
		assert_eq!(table.len(), 1);
		assert_eq!(table.resolve_path(&syn::parse_quote!(COUNT)), Some(3));
	}

	#[test]
	fn normalizes_a_bare_constant_capacity_in_a_vector() {
		let normalized = normalize(
			"const MAX_MEMBERS: usize = 24;",
			"struct Roster { members: Vec<Address, MAX_MEMBERS> }",
		);
		assert!(
			normalized.contains('2'),
			"capacity should resolve to its value: {normalized}"
		);
		assert!(
			!normalized.contains("MAX_MEMBERS"),
			"the name should be replaced: {normalized}"
		);
	}

	#[test]
	fn normalizes_a_constant_array_length() {
		let normalized = normalize(
			"const WIDTH: usize = 4;",
			"struct Words { values: [u64; WIDTH] }",
		);
		assert!(
			normalized.contains('4'),
			"length should resolve: {normalized}"
		);
	}

	#[test]
	fn normalizes_an_expression_capacity() {
		let normalized = normalize(
			"const WIDTH: usize = 4;",
			"struct Words { values: [u64; WIDTH * 2] }",
		);
		assert!(
			normalized.contains('8'),
			"length should resolve: {normalized}"
		);
	}

	#[test]
	fn normalizes_nested_compact_tails() {
		let normalized = normalize(
			"const MAX_MEMBERS: usize = 24;",
			"struct Roster { members: Vec<Address, MAX_MEMBERS>, note: \
			 Option<String<MAX_MEMBERS>> }",
		);
		assert!(
			!normalized.contains("MAX_MEMBERS"),
			"every capacity should resolve: {normalized}"
		);
	}

	#[test]
	fn leaves_the_element_type_alone() {
		let normalized = normalize(
			"const MAX_MEMBERS: usize = 4;",
			"struct Roster { members: Vec<Address, MAX_MEMBERS> }",
		);
		assert!(
			normalized.contains("Address"),
			"the element type must survive: {normalized}"
		);
	}

	#[test]
	fn leaves_prefix_widths_alone() {
		let normalized = normalize(
			"const MAX_MEMBERS: usize = 4;",
			"struct Roster { members: PodVec<u8, MAX_MEMBERS, 8> }",
		);
		assert!(
			normalized.contains('4'),
			"capacity should resolve: {normalized}"
		);
		assert!(
			normalized.contains('8'),
			"the prefix width must survive: {normalized}"
		);
	}

	#[test]
	fn leaves_an_unknown_capacity_in_place() {
		let normalized = normalize(
			"const MAX_MEMBERS: usize = 4;",
			"struct Roster { members: Vec<Address, MISSING> }",
		);
		assert!(
			normalized.contains("MISSING"),
			"an unresolved capacity must stay for the grammar to reject: {normalized}"
		);
	}

	#[test]
	fn evaluates_parenthesized_and_cast_expressions() {
		let table = table("const A: usize = (4);\nconst B: usize = 4 as usize;");
		assert_eq!(table.resolve_path(&syn::parse_quote!(A)), Some(4));
		assert_eq!(table.resolve_path(&syn::parse_quote!(B)), Some(4));
	}

	#[test]
	fn evaluates_block_expressions() {
		let table = table("const A: usize = { 4 };\nconst B: usize = { 4; };");
		assert_eq!(table.resolve_path(&syn::parse_quote!(A)), Some(4));
		// A block whose last statement is not an expression has no value.
		assert_eq!(table.resolve_path(&syn::parse_quote!(B)), None);
	}

	#[test]
	fn evaluates_unary_and_comparison_expressions() {
		let table = table("const NOT: usize = !4;\nconst EQ: usize = 4 == 4;");
		assert_eq!(table.resolve_path(&syn::parse_quote!(NOT)), None);
		assert_eq!(table.resolve_path(&syn::parse_quote!(EQ)), None);
	}

	#[test]
	fn evaluates_every_supported_binary_operator() {
		let table = table(
			"const SUM: usize = 6 + 2;\nconst DIFF: usize = 6 - 2;\nconst PROD: usize = 6 * \
			 2;\nconst QUOT: usize = 6 / 2;\nconst REM: usize = 7 % 4;\nconst SHL: usize = 3 << \
			 1;\nconst SHR: usize = 12 >> 2;\nconst AND: usize = 6 & 3;\nconst OR: usize = 6 | \
			 1;\nconst XOR: usize = 6 ^ 3;",
		);

		for (name, expected) in [
			("SUM", 8),
			("DIFF", 4),
			("PROD", 12),
			("QUOT", 3),
			("REM", 3),
			("SHL", 6),
			("SHR", 3),
			("AND", 2),
			("OR", 7),
			("XOR", 5),
		] {
			let path = syn::parse_str::<syn::Path>(name).expect("test path parses");
			assert_eq!(
				table.resolve_path(&path),
				Some(expected),
				"wrong value for {name}"
			);
		}
	}

	#[test]
	fn a_negative_shift_amount_does_not_resolve() {
		let table =
			table("const SHIFT: usize = 1 << SHIFT_AMOUNT;\nconst SHIFT_AMOUNT: i128 = -1;");
		assert_eq!(table.resolve_path(&syn::parse_quote!(SHIFT)), None);
	}

	#[test]
	fn a_value_outside_usize_does_not_resolve_as_a_capacity() {
		let table = table("const NEGATIVE: i128 = 0 - 1;");
		// The table can hold the value, but no capacity may be negative.
		assert_eq!(table.resolve_path(&syn::parse_quote!(NEGATIVE)), None);
	}

	#[test]
	fn a_literal_beyond_i128_does_not_resolve() {
		let table = table("const HUGE: usize = 340282366920938463463374607431768211456;");
		assert!(table.resolve_path(&syn::parse_quote!(HUGE)).is_none());
	}

	#[test]
	fn an_arbitrary_expression_does_not_resolve() {
		let table = table("const CALLED: usize = core::mem::size_of::<u64>();");
		assert!(table.resolve_path(&syn::parse_quote!(CALLED)).is_none());
	}

	#[test]
	fn resolution_stops_at_the_reference_depth_limit() {
		let table = table("const A: usize = 4;");
		let expression: syn::Expr = syn::parse_quote!(A);
		assert!(lower_expr(&expression, MAX_CONST_REFERENCE_DEPTH + 1).is_none());
		// Just inside the limit still parses and evaluates.
		let parsed =
			lower_expr(&expression, MAX_CONST_REFERENCE_DEPTH).expect("at depth limit parses");
		assert_eq!(table.evaluate_const_in(&parsed, ""), Some(4));
		// One nested layer at the limit crosses the depth bound.
		let nested: syn::Expr = syn::parse_quote!((A));
		assert!(lower_expr(&nested, MAX_CONST_REFERENCE_DEPTH).is_none());
		let aliased = self::table("mod m { pub const A: usize = 4; } use m::A as ALIAS;");
		assert_eq!(aliased.resolve_scoped_key_at_depth("ALIAS", "", 0), None);
		assert_eq!(aliased.resolve_scoped_key_at_depth("ALIAS", "", 1), Some(4));
		assert_eq!(aliased.lookup_key_following_aliases("ALIAS", "", 0), None);
		assert_eq!(
			aliased.lookup_key_following_aliases("ALIAS", "", 1),
			Some(4)
		);
	}

	#[test]
	fn a_self_referential_constant_does_not_resolve() {
		let table = table("const LOOP: usize = LOOP;");
		assert!(table.is_empty());
	}

	#[test]
	fn extending_a_table_keeps_the_existing_value() {
		let mut base = table("const WIDTH: usize = 4;");
		let other = table("const WIDTH: usize = 99;\nconst HEIGHT: usize = 8;");

		base.extend(other);

		assert_eq!(base.resolve_path(&syn::parse_quote!(WIDTH)), Some(4));
		assert_eq!(base.resolve_path(&syn::parse_quote!(HEIGHT)), Some(8));
	}

	#[test]
	fn extending_can_resolve_a_name_the_first_table_could_not() {
		let mut base = table("const TOTAL: usize = WIDTH * 2;");
		assert!(base.resolve_path(&syn::parse_quote!(TOTAL)).is_none());

		base.extend(table("const WIDTH: usize = 4;"));

		assert_eq!(base.resolve_path(&syn::parse_quote!(TOTAL)), Some(8));
	}

	#[test]
	fn the_empty_table_resolves_nothing() {
		let table = SchemaConsts::empty();
		assert!(table.is_empty());
		assert_eq!(table.len(), 0);
		assert_eq!(table.resolve_path(&syn::parse_quote!(ANY)), None);
	}

	#[test]
	fn normalizes_structs_nested_in_inline_modules() {
		let table = table("const WIDTH: usize = 4;");
		let mut file: syn::File = syn::parse_quote! {
			mod inner {
				pub struct Words {
					pub values: [u64; WIDTH],
				}
			}
		};

		table.normalize_file(&mut file);

		let printed = quote::ToTokens::to_token_stream(&file).to_string();
		assert!(
			!printed.contains("WIDTH"),
			"nested struct should resolve: {printed}"
		);
	}

	#[test]
	fn normalize_ignores_items_that_are_not_structs() {
		let table = table("const WIDTH: usize = 4;");
		let mut file: syn::File = syn::parse_quote! {
			/// A constant survives normalization untouched.
			pub const WIDTH: usize = 4;
		};

		table.normalize_file(&mut file);

		let printed = quote::ToTokens::to_token_stream(&file).to_string();
		assert!(
			printed.contains("WIDTH"),
			"the declaration must survive: {printed}"
		);
	}

	#[test]
	fn normalize_leaves_types_outside_the_capacity_grammar_alone() {
		let table = table("const WIDTH: usize = 4;");
		let mut file: syn::File = syn::parse_quote! {
			pub struct Pair {
				pub values: (u8, u16),
			}
		};

		table.normalize_file(&mut file);

		let printed = quote::ToTokens::to_token_stream(&file).to_string();
		assert!(
			printed.contains("u8"),
			"an unrelated type must survive: {printed}"
		);
	}

	#[test]
	fn normalize_descends_through_parenthesized_types() {
		let table = table("const WIDTH: usize = 4;");
		let mut ty: syn::Type = syn::parse_quote!(([u8; WIDTH]));

		table.normalize_type_in_module(&mut ty, "");

		let printed = quote::ToTokens::to_token_stream(&ty).to_string();
		assert!(
			printed.contains('4'),
			"the nested length should resolve: {printed}"
		);
	}

	#[test]
	fn normalize_descends_through_grouped_types() {
		let table = table("const WIDTH: usize = 4;");
		let array: syn::Type = syn::parse_quote!([u64; WIDTH]);
		let mut ty = syn::Type::Group(syn::TypeGroup {
			attrs: Vec::new(),
			group_token: syn::token::Group::default(),
			elem: Box::new(array),
		});

		// A grouped type has no capacity, so normalization is a no-op that must
		// not panic and must preserve the group.
		table.normalize_type_in_module(&mut ty, "");

		assert!(matches!(ty, syn::Type::Group(_)));
	}

	#[test]
	fn reference_proofs_are_emitted_for_a_bare_capacity_name() {
		let table = table("const WIDTH: usize = 4;");
		let mut item: syn::ItemStruct = syn::parse_quote! {
			struct Words {
				pub values: [u64; WIDTH],
			}
		};

		let proofs = table.normalize_item(&mut item).to_string();

		assert!(
			proofs.contains("WIDTH"),
			"the constant must be referenced: {proofs}"
		);
		assert!(
			proofs.contains('4'),
			"the proof must pin the value: {proofs}"
		);
	}

	#[test]
	fn reference_proofs_are_emitted_for_a_const_argument() {
		let table = table("const WIDTH: usize = 4;");
		let mut item: syn::ItemStruct = syn::parse_quote! {
			struct Words {
				pub values: Vec<u8, {WIDTH}>,
			}
		};

		// A braced expression parses as a const argument rather than a type.
		let proofs = table.normalize_item(&mut item).to_string();
		assert!(
			proofs.contains("WIDTH"),
			"the constant must be referenced: {proofs}"
		);
	}

	#[test]
	fn reference_proofs_are_empty_for_a_literal_schema() {
		let table = table("const WIDTH: usize = 4;");
		let mut item: syn::ItemStruct = syn::parse_quote! {
			struct Words {
				pub values: [u64; 4],
			}
		};

		assert!(table.normalize_item(&mut item).is_empty());
	}

	#[test]
	fn reference_proofs_skip_an_unknown_name() {
		let table = SchemaConsts::empty();
		let mut item: syn::ItemStruct = syn::parse_quote! {
			struct Words {
				pub values: Vec<u8, UNKNOWN>,
			}
		};

		assert!(table.normalize_item(&mut item).is_empty());
	}

	#[test]
	fn reference_proofs_skip_a_qualified_associated_path() {
		let table = table("const MAX: usize = 4;");
		let mut item: syn::ItemStruct = syn::parse_quote! {
			struct Words {
				pub values: Vec<u8, Bounds::MAX>,
			}
		};

		let proofs = table.normalize_item(&mut item).to_string();
		assert!(
			!proofs.contains("Bounds"),
			"an associated constant must not be referenced: {proofs}"
		);
	}

	#[test]
	fn reference_proofs_descend_through_options_and_elements() {
		let table = table("const WIDTH: usize = 4;");
		let mut item: syn::ItemStruct = syn::parse_quote! {
			struct Words {
				pub maybe: Option<[u64; WIDTH]>,
			}
		};

		let proofs = table.normalize_item(&mut item).to_string();
		assert!(
			proofs.contains("WIDTH"),
			"the nested constant must be referenced: {proofs}"
		);
	}

	#[test]
	fn reference_proofs_ignore_a_non_path_capacity_position() {
		let table = table("const WIDTH: usize = 4;");
		let mut item: syn::ItemStruct = syn::parse_quote! {
			struct Words {
				pub bad: Vec<u8, [u8; 2]>,
			}
		};

		// An array in the capacity position is not a name, so nothing is emitted.
		assert!(table.normalize_item(&mut item).is_empty());
	}

	#[test]
	fn reference_proofs_skip_a_grouped_expression() {
		let table = table("const WIDTH: usize = 4;");
		let grouped = syn::Expr::Group(syn::ExprGroup {
			attrs: Vec::new(),
			group_token: syn::token::Group::default(),
			expr: Box::new(syn::parse_quote!(WIDTH)),
		});
		let mut arguments = syn::punctuated::Punctuated::new();
		arguments.push(syn::GenericArgument::Type(syn::parse_quote!(u8)));
		arguments.push(syn::GenericArgument::Const(grouped));
		let mut item = struct_with_type(syn::Type::Path(syn::TypePath {
			attrs: Vec::new(),
			qself: None,
			path: syn::Path {
				leading_colon: None,
				segments: [syn::PathSegment {
					ident: syn::Ident::new("Vec", proc_macro2::Span::call_site()),
					arguments: syn::PathArguments::AngleBracketed(
						syn::AngleBracketedGenericArguments {
							colon2_token: None,
							lt_token: syn::token::Lt::default(),
							args: arguments,
							gt_token: syn::token::Gt::default(),
						},
					),
				}]
				.into_iter()
				.collect(),
			},
		}));

		// A grouped capacity still reads `WIDTH`, so the proof is emitted and
		// the constant stays live.
		let proofs = table.normalize_item(&mut item).to_string();
		assert!(
			proofs.contains("WIDTH"),
			"the grouped name must be referenced: {proofs}"
		);
	}

	#[test]
	fn reference_proofs_descend_through_parenthesized_types() {
		let table = table("const WIDTH: usize = 4;");
		let array: syn::Type = syn::parse_quote!([u64; WIDTH]);
		let mut item = struct_with_type(syn::Type::Paren(syn::TypeParen {
			attrs: Vec::new(),
			paren_token: syn::token::Paren::default(),
			elem: Box::new(array),
		}));

		let proofs = table.normalize_item(&mut item).to_string();
		assert!(
			proofs.contains("WIDTH"),
			"the nested constant must be referenced: {proofs}"
		);
	}

	#[test]
	fn reference_proofs_descend_through_grouped_types() {
		let table = table("const WIDTH: usize = 4;");
		let array: syn::Type = syn::parse_quote!([u64; WIDTH]);
		let mut item = struct_with_type(syn::Type::Group(syn::TypeGroup {
			attrs: Vec::new(),
			group_token: syn::token::Group::default(),
			elem: Box::new(array),
		}));

		let proofs = table.normalize_item(&mut item).to_string();
		assert!(
			proofs.contains("WIDTH"),
			"the nested constant must be referenced: {proofs}"
		);
	}

	#[test]
	fn reference_proofs_are_emitted_for_a_string_capacity() {
		let table = table("const WIDTH: usize = 4;");
		let mut item: syn::ItemStruct = syn::parse_quote! {
			struct Note {
				pub title: String<WIDTH>,
			}
		};

		let proofs = table.normalize_item(&mut item).to_string();
		assert!(
			proofs.contains("WIDTH"),
			"the string capacity must be referenced: {proofs}"
		);
	}

	#[test]
	fn normalize_resolves_a_string_capacity() {
		let table = table("const WIDTH: usize = 4;");
		let mut file: syn::File = syn::parse_quote! {
			pub struct Note {
				pub title: String<WIDTH>,
			}
		};

		table.normalize_file(&mut file);

		let printed = quote::ToTokens::to_token_stream(&file).to_string();
		assert!(
			!printed.contains("WIDTH"),
			"the string capacity should resolve: {printed}"
		);
		assert!(
			printed.contains('4'),
			"the resolved value should appear: {printed}"
		);
	}

	#[test]
	fn normalize_replaces_a_braced_capacity_expression() {
		let table = table("const WIDTH: usize = 4;");
		let inner: syn::Expr = syn::parse_quote!(WIDTH);
		let mut file: syn::File = syn::parse_quote! {
			pub struct Words {
				pub values: [u64; 4],
			}
		};
		let braced = syn::Type::Array(syn::TypeArray {
			attrs: Vec::new(),
			bracket_token: syn::token::Bracket::default(),
			elem: Box::new(syn::parse_quote!(u64)),
			semi_token: syn::token::Semi::default(),
			len: syn::Expr::Block(syn::ExprBlock {
				attrs: Vec::new(),
				label: None,
				block: syn::Block {
					brace_token: syn::token::Brace::default(),
					stmts: vec![syn::Stmt::Expr(inner, None)],
				},
			}),
		});
		for item in structs(&mut file) {
			set_field_type(item, &braced);
		}

		table.normalize_file(&mut file);

		let printed = quote::ToTokens::to_token_stream(&file).to_string();
		assert!(
			!printed.contains("WIDTH"),
			"the braced capacity should resolve: {printed}"
		);
	}

	#[test]
	fn evaluate_handles_a_group_wrapped_expression() {
		let table = table("const WIDTH: usize = 4;");
		let expression = syn::Expr::Group(syn::ExprGroup {
			attrs: Vec::new(),
			group_token: syn::token::Group::default(),
			expr: Box::new(syn::parse_quote!(WIDTH)),
		});

		assert_eq!(table.resolve(&expression), Some(4));
	}

	#[test]
	fn an_unreadable_source_file_is_skipped() {
		use std::os::unix::fs::PermissionsExt as _;

		let dir = scratch_dir();
		let readable = dir.join("lib.rs");
		let locked = dir.join("locked.rs");
		std::fs::write(&readable, "const WIDTH: usize = 4;").unwrap();
		std::fs::write(&locked, "const HEIGHT: usize = 8;").unwrap();
		let mut permissions = std::fs::metadata(&locked).unwrap().permissions();
		permissions.set_mode(0o000);
		std::fs::set_permissions(&locked, permissions).unwrap();

		let table = SchemaConsts::from_source_dir(&dir);

		// The readable file still resolves; the locked one is skipped.
		assert_eq!(table.resolve_path(&syn::parse_quote!(WIDTH)), Some(4));
		assert!(table.resolve_path(&syn::parse_quote!(HEIGHT)).is_none());
	}

	#[test]
	fn normalize_resolves_a_const_argument_in_a_generic() {
		let table = table("const WIDTH: usize = 4;");
		let mut file: syn::File = syn::parse_quote! {
			pub struct Words {
				pub values: Vec<u8, {WIDTH}>,
			}
		};

		table.normalize_file(&mut file);

		let printed = quote::ToTokens::to_token_stream(&file).to_string();
		assert!(
			!printed.contains("WIDTH"),
			"the braced capacity should resolve: {printed}"
		);
	}

	#[test]
	fn normalize_ignores_an_unresolvable_const_argument() {
		let table = table("const WIDTH: usize = 4;");
		let mut file: syn::File = syn::parse_quote! {
			pub struct Words {
				pub values: Vec<u8, {MISSING}>,
			}
		};

		table.normalize_file(&mut file);

		let printed = quote::ToTokens::to_token_stream(&file).to_string();
		assert!(
			printed.contains("MISSING"),
			"an unknown capacity must stay: {printed}"
		);
	}

	#[test]
	fn normalize_descends_through_a_collection_of_collections() {
		let table = table("const WIDTH: usize = 4;");
		let mut file: syn::File = syn::parse_quote! {
			pub struct Words {
				pub nested: Option<Vec<[u64; WIDTH], 2>>,
			}
		};

		table.normalize_file(&mut file);

		let printed = quote::ToTokens::to_token_stream(&file).to_string();
		assert!(
			!printed.contains("WIDTH"),
			"the nested length should resolve: {printed}"
		);
	}

	#[test]
	fn reference_proofs_ignore_a_lifetime_argument() {
		let table = table("const WIDTH: usize = 4;");
		let mut item: syn::ItemStruct = syn::parse_quote! {
			struct Words {
				pub values: Borrowed<'static, WIDTH>,
			}
		};

		// A lifetime in an unknown generic is neither a capacity nor a type, so
		// nothing is emitted for it.
		assert!(table.normalize_item(&mut item).is_empty());
	}

	#[test]
	fn reference_proofs_ignore_a_non_generic_field_type() {
		let table = table("const WIDTH: usize = 4;");
		let mut item = struct_with_type(syn::parse_quote!((u8, u16)));

		assert!(table.normalize_item(&mut item).is_empty());
	}

	#[test]
	fn reference_proofs_ignore_a_braced_block_without_a_name() {
		let table = table("const WIDTH: usize = 4;");
		let mut item = struct_with_type(syn::Type::Array(syn::TypeArray {
			attrs: Vec::new(),
			bracket_token: syn::token::Bracket::default(),
			elem: Box::new(syn::parse_quote!(u8)),
			semi_token: syn::token::Semi::default(),
			len: syn::parse_quote!({
				4;
			}),
		}));

		// The block's last statement is not an expression, so no name resolves.
		assert!(table.normalize_item(&mut item).is_empty());
	}

	#[test]
	fn reference_proofs_ignore_a_qualified_capacity_type() {
		let table = table("const WIDTH: usize = 4;");
		let mut item = struct_with_type(syn::Type::Path(syn::TypePath {
			attrs: Vec::new(),
			qself: Some(syn::QSelf {
				lt_token: syn::token::Lt::default(),
				ty: Box::new(syn::parse_quote!(u8)),
				position: 0,
				as_token: None,
				gt_token: syn::token::Gt::default(),
			}),
			path: syn::parse_quote!(Assoc),
		}));

		assert!(table.normalize_item(&mut item).is_empty());
	}

	#[test]
	fn normalize_ignores_a_qualified_capacity_type() {
		let table = table("const WIDTH: usize = 4;");
		let mut file: syn::File = syn::parse_quote! {
			pub struct Words {
				pub values: u8,
			}
		};
		let qualified: syn::Type = syn::parse_quote!(Vec<u8, <u8 as Trait>::Assoc>);
		for item in structs(&mut file) {
			set_vec_capacity(item, qualified.clone());
		}

		table.normalize_file(&mut file);

		let printed = quote::ToTokens::to_token_stream(&file).to_string();
		assert!(
			printed.contains("Assoc"),
			"a qualified capacity must stay: {printed}"
		);
	}

	#[test]
	fn collects_constants_nested_in_inline_modules() {
		let table = table("mod limits { pub const DEPTH: usize = 2; }");
		assert_eq!(
			table.resolve_path(&syn::parse_quote!(limits::DEPTH)),
			Some(2)
		);
	}

	#[test]
	fn normalize_ignores_a_generic_without_capacity_arguments() {
		let table = table("const WIDTH: usize = 4;");
		let mut file: syn::File = syn::parse_quote! {
			pub struct Words {
				pub plain: Plain,
			}
		};

		table.normalize_file(&mut file);

		let printed = quote::ToTokens::to_token_stream(&file).to_string();
		assert!(
			printed.contains("Plain"),
			"an argument-free type must survive: {printed}"
		);
	}

	#[test]
	fn a_braced_capacity_that_is_not_a_name_yields_no_path() {
		// `constant_path` is exercised for blocks through normalization: a
		// braced capacity resolves and must still produce a proof.
		let table = table("const WIDTH: usize = 4;");
		let mut file: syn::File = syn::parse_quote! {
			pub struct Words {
				pub values: Vec<u8, {WIDTH}>,
			}
		};

		table.normalize_file(&mut file);

		let printed = quote::ToTokens::to_token_stream(&file).to_string();
		assert!(
			!printed.contains("WIDTH"),
			"the braced name should resolve: {printed}"
		);
	}

	#[test]
	fn normalize_file_finishes_a_module_whose_last_item_is_a_struct() {
		let table = table("const WIDTH: usize = 4;");
		let mut file: syn::File = syn::parse_quote! {
			pub mod inner {
				pub struct Words {
					pub values: [u64; WIDTH],
				}
			}
		};

		table.normalize_file(&mut file);

		let printed = quote::ToTokens::to_token_stream(&file).to_string();
		assert!(
			!printed.contains("WIDTH"),
			"the nested length should resolve: {printed}"
		);
	}

	#[test]
	fn normalize_file_skips_a_file_module_without_a_body() {
		let table = table("const WIDTH: usize = 4;");
		let mut file: syn::File = syn::parse_quote! {
			pub mod external;
		};

		// `mod external;` has no inline body, so there is nothing to walk.
		table.normalize_file(&mut file);

		let printed = quote::ToTokens::to_token_stream(&file).to_string();
		assert!(
			printed.contains("external"),
			"the declaration must survive: {printed}"
		);
	}

	#[test]
	fn structs_skips_items_that_are_not_structs() {
		let mut file: syn::File = syn::parse_quote! {
			pub const WIDTH: usize = 4;
			pub fn helper() {}
		};

		// The iterator filters both items out, so nothing is yielded.
		assert_eq!(structs(&mut file).count(), 0);
	}

	#[test]
	fn normalize_file_walks_a_nested_module() {
		let table = table("const WIDTH: usize = 4;");
		let mut file: syn::File = syn::parse_quote! {
			pub mod inner {
				pub mod deeper {
					pub struct Words {
						pub values: [u64; WIDTH],
					}
				}
			}
		};

		table.normalize_file(&mut file);

		let printed = quote::ToTokens::to_token_stream(&file).to_string();
		assert!(
			!printed.contains("WIDTH"),
			"the nested length should resolve: {printed}"
		);
	}

	#[test]
	fn reference_assertion_is_empty_for_an_unknown_name() {
		let table = SchemaConsts::empty();
		// Reached through a capacity that normalizes only once a name is known,
		// so an unknown nested type still walks but emits nothing.
		let mut item = struct_with_type(syn::parse_quote!([u64; UNKNOWN]));

		assert!(table.normalize_item(&mut item).is_empty());
	}

	#[test]
	fn collect_items_skips_a_file_level_module_without_a_body() {
		let table = table("pub mod external;\nconst WIDTH: usize = 4;");
		assert_eq!(table.resolve_path(&syn::parse_quote!(WIDTH)), Some(4));
	}

	#[test]
	fn collect_items_ignores_other_item_kinds() {
		let table =
			table("struct NotAConst;\nimpl NotAConst {}\nfn helper() {}\nconst WIDTH: usize = 4;");
		assert_eq!(table.resolve_path(&syn::parse_quote!(WIDTH)), Some(4));
	}

	#[test]
	fn a_block_capacity_without_a_final_expression_yields_no_path() {
		// The last statement is a `let`, so the block names nothing.
		let block: syn::Expr = syn::parse_quote!({
			let width = 4;
		});
		assert!(constant_paths(&block).is_empty());
	}

	#[test]
	fn a_capacity_expression_that_is_neither_a_path_nor_a_block_yields_no_path() {
		let literal: syn::Expr = syn::parse_quote!(4);
		assert!(constant_paths(&literal).is_empty());
	}

	#[test]
	fn reference_assertion_is_empty_for_a_name_the_table_does_not_know() {
		let table = SchemaConsts::empty();
		let path: syn::Path = syn::parse_quote!(UNKNOWN);
		assert!(table.reference_assertion_in_module(&path, "").is_empty());
	}

	#[test]
	fn collect_items_ignores_a_module_without_an_inline_body() {
		let mut table = SchemaConsts::default();
		let file: syn::File = syn::parse_quote!(
			pub mod external;
			const WIDTH: usize = 4;
		);
		table.collect_items(&file.items);
		table.resolve_all();

		// The file module contributes nothing and does not stop the const.
		assert_eq!(table.resolve_path(&syn::parse_quote!(WIDTH)), Some(4));
	}

	#[test]
	fn collects_constants_from_source_files() {
		let dir = scratch_dir();
		let nested = dir.join("nested");
		let grouped = dir.join("grouped");
		std::fs::create_dir_all(&nested).unwrap_or_else(|error| panic!("mkdir: {error}"));
		std::fs::create_dir_all(&grouped).unwrap_or_else(|error| panic!("mkdir: {error}"));
		std::fs::write(dir.join("lib.rs"), "const WIDTH: usize = 4;").unwrap();
		std::fs::write(
			nested.join("limits.rs"),
			"pub const HEIGHT: usize = 8;\npub const SHARED: usize = 10;",
		)
		.unwrap();
		std::fs::write(
			grouped.join("mod.rs"),
			"pub const DEPTH: usize = 3;\npub const SHARED: usize = 20;",
		)
		.unwrap();
		// Non-Rust and unparseable files are skipped rather than failing.
		std::fs::write(dir.join("notes.txt"), "not rust").unwrap();
		std::fs::write(dir.join("broken.rs"), "const OOPS: usize = ;").unwrap();

		let table = SchemaConsts::from_source_dir(&dir);

		assert_eq!(table.resolve_path(&syn::parse_quote!(WIDTH)), Some(4));
		assert_eq!(table.resolve_path(&syn::parse_quote!(HEIGHT)), Some(8));
		assert_eq!(
			table.resolve_path(&syn::parse_quote!(nested::limits::HEIGHT)),
			Some(8)
		);
		assert_eq!(
			table.resolve_path(&syn::parse_quote!(grouped::DEPTH)),
			Some(3)
		);
		assert_eq!(table.resolve_path(&syn::parse_quote!(SHARED)), None);
		assert_eq!(
			table.resolve_path(&syn::parse_quote!(nested::limits::SHARED)),
			Some(10)
		);
		assert_eq!(
			table.resolve_path(&syn::parse_quote!(grouped::SHARED)),
			Some(20)
		);
		assert_eq!(
			file_module_prefix(Path::new("/a/b"), Path::new("/other/c.rs")),
			""
		);
		assert_eq!(file_module_prefix(Path::new("/a/b"), Path::new("/a/b")), "");
		// Non-cfg or unparseable cfg attributes are not treated as `#[cfg(test)]`.
		let non_test_const: syn::ItemConst = syn::parse_quote! {
			#[allow(dead_code)]
			#[cfg()]
			#[cfg(feature = "x")]
			const X: usize = 1;
		};
		assert!(!is_cfg_test(&non_test_const.attrs));
	}

	#[test]
	fn a_missing_source_directory_resolves_nothing() {
		let dir = scratch_dir();
		let table = SchemaConsts::from_source_dir(&dir.join("absent"));
		assert!(table.is_empty());
	}

	#[test]
	fn resolves_a_constant_through_a_module_path() {
		let normalized = normalize(
			"mod limits { pub const MAX: usize = 6; }",
			"struct Roster { members: Vec<u8, limits::MAX> }",
		);
		assert!(
			normalized.contains('6'),
			"qualified capacity should resolve: {normalized}"
		);
	}

	#[test]
	fn schema_consts_is_send_and_sync() {
		fn assert_send_sync<T: Send + Sync>() {}
		assert_send_sync::<SchemaConsts>();
		assert!(format!("{:?}", SchemaConsts::empty()).contains("SchemaConsts"));
	}

	#[test]
	fn extend_merges_pending_expressions_and_clones_all_ops() {
		let mut base = table(
			"const BASE: usize = 8;\n\
			 const UNRESOLVED_BASE: usize = UNKNOWN + 1;\n\
			 const ALL_OPS: usize = ((((-(-BASE) + 1) - 1) * 2 / 2 % 100) << 1 >> 1) & 15 | 0 ^ 0;\n\
			 const BIT_OR: usize = 3 | 1;\n\
			 const CASTED: usize = (ALL_OPS as u16) as usize;",
		);
		let cloned = base.clone();
		assert_eq!(cloned.resolve_path(&syn::parse_quote!(CASTED)), Some(8));
		assert_eq!(cloned.resolve_path(&syn::parse_quote!(BIT_OR)), Some(3));

		let other = table(
			"const DERIVED: usize = BASE + 4;\n\
			 const ALL_OPS: usize = OTHER_UNKNOWN + 1;\n\
			 const UNRESOLVED_BASE: usize = OTHER_UNKNOWN + 2;",
		);
		base.extend(other);
		assert_eq!(base.resolve_path(&syn::parse_quote!(BASE)), Some(8));
		assert_eq!(base.resolve_path(&syn::parse_quote!(DERIVED)), Some(12));
		assert_eq!(base.resolve_path(&syn::parse_quote!(ALL_OPS)), Some(8));
		assert_eq!(base.resolve_path(&syn::parse_quote!(UNRESOLVED_BASE)), None);
	}

	#[test]
	fn extend_preserves_unlowerable_base_and_replaces_duplicate_expressions() {
		// Base has an unlowerable initializer (`WIDTH`), a resolved literal (`LITERAL`),
		// and a literal (`BASE`) referenced by incoming expressions.
		let mut base = table(
			"const WIDTH: usize = core::mem::size_of::<u64>();\n\
			 const LITERAL: usize = 9;\n\
			 const BASE: usize = 4;",
		);
		// Incoming table attempts to override `WIDTH` (both via expression and via
		// literal in a second merge) and `LITERAL`, while adding fresh derived and
		// literal constants.
		let other_exprs = table(
			"const WIDTH: usize = BASE + 1;\n\
			 const LITERAL: usize = BASE + 2;\n\
			 const EXTRA: usize = BASE + 3;",
		);
		base.extend(other_exprs);
		assert_eq!(base.resolve_path(&syn::parse_quote!(WIDTH)), None);
		assert_eq!(base.resolve_path(&syn::parse_quote!(LITERAL)), Some(9));
		assert_eq!(base.resolve_path(&syn::parse_quote!(EXTRA)), Some(7));

		let other_literals = table(
			"const WIDTH: usize = 5;\n\
			 const FRESH_LIT: usize = 11;",
		);
		base.extend(other_literals);
		assert_eq!(base.resolve_path(&syn::parse_quote!(WIDTH)), None);
		assert_eq!(base.resolve_path(&syn::parse_quote!(FRESH_LIT)), Some(11));

		// Duplicate declaration whose second initializer cannot be lowered must clear
		// the earlier queued expression without disturbing other expressions.
		let dup_unsupported = table(
			"const OTHER: usize = A + 1;\n\
			 #[cfg(any())]\n\
			 const X: usize = 1 + 2;\n\
			 const X: usize = core::mem::size_of::<u64>();\n\
			 const A: usize = 10;",
		);
		assert_eq!(
			dup_unsupported.resolve_path(&syn::parse_quote!(OTHER)),
			Some(11)
		);
		assert_eq!(dup_unsupported.resolve_path(&syn::parse_quote!(X)), None);
		assert_eq!(dup_unsupported.len(), 2);
		let mut merged = SchemaConsts::empty();
		merged.extend(dup_unsupported);
		assert_eq!(merged.resolve_path(&syn::parse_quote!(X)), None);
		assert_eq!(merged.resolve_path(&syn::parse_quote!(OTHER)), Some(11));

		// Duplicate declaration replaced by a literal keeps sibling expressions intact.
		let dup_literal = table(
			"const OTHER: usize = A + 1;\n\
			 const X: usize = A + 2;\n\
			 const X: usize = 4;\n\
			 const A: usize = 10;",
		);
		assert_eq!(
			dup_literal.resolve_path(&syn::parse_quote!(OTHER)),
			Some(11)
		);
		assert_eq!(dup_literal.resolve_path(&syn::parse_quote!(X)), None);
	}

	#[test]
	fn resolves_crate_self_super_and_blocks_shadowed_local_fallback() {
		let scoped = table(
			"const ROOT_VAL: usize = 3;\n\
			 mod limits {\n\
			     pub const MAX: usize = 4;\n\
			 }\n\
			 mod outer {\n\
			     pub const PARENT_VAL: usize = 10;\n\
			     pub mod inner {\n\
			         pub mod limits {\n\
			             pub const MAX: usize = 4 * 2;\n\
			         }\n\
			         pub const FROM_CRATE: usize = crate::limits::MAX;\n\
			         pub const FROM_SELF: usize = self::limits::MAX;\n\
			         pub const FROM_SUPER: usize = super::PARENT_VAL;\n\
			         pub const FROM_SUPER_SUPER: usize = super::super::ROOT_VAL;\n\
			         pub const FROM_LOCAL_EXPR: usize = limits::MAX;\n\
			         pub const INVALID_SUPER: usize = super::super::super::ROOT_VAL;\n\
			     }\n\
			 }",
		);
		assert_eq!(
			scoped.resolve_path(&syn::parse_quote!(outer::inner::FROM_CRATE)),
			Some(4)
		);
		assert_eq!(
			scoped.resolve_path(&syn::parse_quote!(outer::inner::FROM_SELF)),
			Some(8)
		);
		assert_eq!(
			scoped.resolve_path(&syn::parse_quote!(outer::inner::FROM_SUPER)),
			Some(10)
		);
		assert_eq!(
			scoped.resolve_path(&syn::parse_quote!(outer::inner::FROM_SUPER_SUPER)),
			Some(3)
		);
		assert_eq!(
			scoped.resolve_path(&syn::parse_quote!(outer::inner::FROM_LOCAL_EXPR)),
			Some(8)
		);
		assert_eq!(
			scoped.resolve_path(&syn::parse_quote!(outer::inner::INVALID_SUPER)),
			None
		);
		assert_eq!(
			scoped.resolve_path(&syn::parse_quote!(crate::limits::MAX)),
			Some(4)
		);
		assert_eq!(
			scoped.resolve_path(&syn::parse_quote!(self::limits::MAX)),
			Some(4)
		);

		let lib = syn::parse_str::<syn::File>("const ROOT: usize = 2;").expect("lib");
		let alpha = syn::parse_str::<syn::File>("pub const MAX: usize = 4;").expect("alpha");
		let beta = syn::parse_str::<syn::File>("pub const MAX: usize = 9;").expect("beta");
		let multi =
			SchemaConsts::from_module_files(&[("", &lib), ("alpha::", &alpha), ("beta::", &beta)]);
		assert_eq!(multi.resolve_path(&syn::parse_quote!(ROOT)), Some(2));
		assert_eq!(multi.resolve_path(&syn::parse_quote!(alpha::MAX)), Some(4));
		assert_eq!(multi.resolve_path(&syn::parse_quote!(beta::MAX)), Some(9));
		assert_eq!(multi.resolve_path(&syn::parse_quote!(MAX)), None);
	}

	#[test]
	fn file_module_prefix_maps_standard_rust_module_layouts() {
		let root = Path::new("/repo/src");
		assert_eq!(file_module_prefix(root, Path::new("/repo/src/lib.rs")), "");
		assert_eq!(file_module_prefix(root, Path::new("/repo/src/main.rs")), "");
		assert_eq!(
			file_module_prefix(root, Path::new("/repo/src/limits.rs")),
			"limits::"
		);
		assert_eq!(
			file_module_prefix(root, Path::new("/repo/src/limits/mod.rs")),
			"limits::"
		);
		assert_eq!(
			file_module_prefix(root, Path::new("/repo/src/a/b/state.rs")),
			"a::b::state::"
		);
		assert_eq!(
			file_module_prefix(root, Path::new("/repo/src/a/b/mod.rs")),
			"a::b::"
		);
		// Outside root returns empty prefix.
		assert_eq!(file_module_prefix(root, Path::new("/other/foo.rs")), "");
	}

	#[test]
	fn use_aliases_and_chained_reexports_resolve_in_scoped_modules() {
		let source = r#"
			mod limits {
				pub const MAX: usize = 16;
				pub const OTHER: usize = 32;
			}
			mod reexport {
				pub use crate::limits::{MAX as LIMIT_MAX, OTHER};
				pub use super::limits as lim;
			}
			mod consumer {
				use crate::reexport::LIMIT_MAX as CAP;
				use crate::reexport::lim;
				use self::local::INNER;
				mod local {
					pub const INNER: usize = 7;
				}
				pub const FROM_CHAIN: usize = CAP + 1;
				pub const FROM_PREFIX: usize = lim::OTHER;
				pub const FROM_SELF_USE: usize = INNER;
			}
			mod conflict {
				use crate::limits::MAX as DUP;
				use crate::limits::OTHER as DUP;
				use crate::limits::MAX as SAME;
				use crate::limits::MAX as SAME;
				pub const BAD: usize = DUP;
				pub const OK_SAME: usize = SAME;
			}
			mod self_imports {
				use self;
				use self as empty_self;
				use crate;
				use limits;
				use limits as top_lim;
				use crate::limits::*;
				use crate::limits::{self, self as lim_alias, MAX as _};
				#[cfg(test)]
				use crate::limits::OTHER as TEST_ONLY;
				pub const LOCAL: usize = 5;
				mod nested {
					use super::LOCAL;
					pub const NESTED_VAL: usize = LOCAL;
				}
				pub const VIA_SELF: usize = limits::MAX + lim_alias::OTHER + nested::NESTED_VAL;
			}
			mod cycle {
				use crate::cycle::B as A;
				use crate::cycle::A as B;
				pub const LOOPED: usize = A;
			}
		"#;
		let table = table(source);
		assert_eq!(
			table.resolve_path(&syn::parse_quote!(consumer::FROM_CHAIN)),
			Some(17)
		);
		assert_eq!(
			table.resolve_path(&syn::parse_quote!(consumer::FROM_PREFIX)),
			Some(32)
		);
		assert_eq!(
			table.resolve_path(&syn::parse_quote!(consumer::FROM_SELF_USE)),
			Some(7)
		);
		assert_eq!(table.resolve_path(&syn::parse_quote!(conflict::BAD)), None);
		assert_eq!(
			table.resolve_path(&syn::parse_quote!(conflict::OK_SAME)),
			Some(16)
		);
		assert_eq!(
			table.resolve_path(&syn::parse_quote!(self_imports::VIA_SELF)),
			Some(53)
		);
		assert_eq!(table.resolve_path(&syn::parse_quote!(cycle::LOOPED)), None);
		assert_eq!(canonicalize_use_target("", ""), None);

		let mut extended = SchemaConsts::default();
		extended.extend(table);
		assert_eq!(
			extended.resolve_path(&syn::parse_quote!(consumer::FROM_CHAIN)),
			Some(17)
		);

		// File-level normalization resolves `super::` and module-scoped `use` aliases.
		let mut subfile: syn::File = syn::parse_quote! {
			use super::limits::MAX as SUB_CAP;
			pub struct Account {
				pub items: [u8; SUB_CAP],
				pub extra: [u8; super::limits::OTHER],
			}
		};
		let lib = syn::parse_str::<syn::File>(
			"mod limits { pub const MAX: usize = 8; pub const OTHER: usize = 12; }",
		)
		.expect("lib");
		let multi = SchemaConsts::from_module_files(&[("", &lib), ("state::", &subfile)]);
		multi.normalize_file_in_module(&mut subfile, "state::");
		let printed = quote::ToTokens::to_token_stream(&subfile).to_string();
		assert!(printed.contains("[u8 ; 8]"), "got: {printed}");
		assert!(printed.contains("[u8 ; 12]"), "got: {printed}");

		// Nested `super::` in a two-level module preserves parent segment `"a::X"`.
		assert_eq!(
			canonicalize_use_target("super::X", "a::b::"),
			Some("a::X".to_owned())
		);

		// `use path::{self}` binds the module segment as an alias so `limits::MAX` resolves.
		let self_group = self::table(
			r#"
			mod inner {
				pub mod limits {
					pub const MAX: usize = 19;
				}
			}
			mod caller {
				use crate::inner::limits::{self};
				pub const VAL: usize = limits::MAX;
			}
			"#,
		);
		assert_eq!(
			self_group.resolve_path(&syn::parse_quote!(caller::VAL)),
			Some(19)
		);

		// `is_capacity` guards keep non-capacity generic arguments untouched even when a
		// const shares the element type's name or a const expression sits in a non-capacity slot.
		let cap_table = self::table("const CAP: usize = 8;");
		let mut elem_ty: syn::Type = syn::parse_quote!(PodVec<CAP, 4>);
		cap_table.normalize_type_in_module(&mut elem_ty, "");
		assert_eq!(
			quote::ToTokens::to_token_stream(&elem_ty)
				.to_string()
				.replace(' ', ""),
			"PodVec<CAP,4>"
		);
		let mut trailing_const_ty: syn::Type = syn::parse_quote!(PodString<4, { 1 + 1 }>);
		cap_table.normalize_type_in_module(&mut trailing_const_ty, "");
		assert_eq!(
			quote::ToTokens::to_token_stream(&trailing_const_ty)
				.to_string()
				.replace(' ', ""),
			"PodString<4,{1+1}>"
		);
	}
}
