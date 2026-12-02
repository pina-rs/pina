//! Lightweight terminal formatting helpers (UTF-8 tables and ANSI Markdown).
//!
//! Keeps CLI binary size and startup time small by avoiding heavy terminal
//! layout and regex crates for our two narrow rendering sites.

use std::fmt::Write as _;
use std::io;
use std::io::Write;

use owo_colors::OwoColorize;

/// Render a condensed UTF-8 box-drawing table matching `UTF8_FULL_CONDENSED`.
///
/// Each row is padded to the column count of `headers`; missing cells default
/// to empty strings and widths follow Unicode scalar counts.
#[must_use]
pub fn render_table(headers: &[&str], rows: &[Vec<String>]) -> String {
	if headers.is_empty() {
		return String::new();
	}

	let mut widths: Vec<usize> = headers
		.iter()
		.map(|header| header.chars().count())
		.collect();

	for row in rows {
		for (index, cell) in row.iter().enumerate().take(widths.len()) {
			widths[index] = widths[index].max(cell.chars().count());
		}
	}

	let mut output = String::new();
	write_border(&mut output, &widths, '┌', '─', '┬', '┐');
	output.push('\n');
	write_row(&mut output, headers.iter().copied(), &widths);
	output.push('\n');
	write_border(&mut output, &widths, '╞', '═', '╪', '╡');

	for row in rows {
		output.push('\n');
		write_row(
			&mut output,
			(0..widths.len()).map(|index| row.get(index).map_or("", String::as_str)),
			&widths,
		);
	}

	output.push('\n');
	write_border(&mut output, &widths, '└', '─', '┴', '┘');

	output
}

fn write_border(
	output: &mut String,
	widths: &[usize],
	left: char,
	fill: char,
	middle: char,
	right: char,
) {
	output.push(left);

	for (index, &width) in widths.iter().enumerate() {
		if index > 0 {
			output.push(middle);
		}

		for _ in 0..(width + 2) {
			output.push(fill);
		}
	}

	output.push(right);
}

fn write_row<'a>(output: &mut String, cells: impl Iterator<Item = &'a str>, widths: &[usize]) {
	output.push('│');

	for (index, (cell, &width)) in cells.zip(widths).enumerate() {
		if index > 0 {
			output.push('┆');
		}

		let pad = width.saturating_sub(cell.chars().count());
		let _ = write!(output, " {cell}{}", " ".repeat(pad + 1));
	}

	output.push('│');
}

/// Render Markdown documentation to an interactive terminal with lightweight ANSI
/// emphasis (headings, fenced code blocks, list markers, inline code).
///
/// # Errors
///
/// Propagates underlying I/O write errors.
pub fn render_markdown_tty(writer: &mut impl Write, content: &str) -> io::Result<()> {
	let mut in_code_block = false;

	for raw_line in content.lines() {
		let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
		let trimmed = line.trim_start();

		if trimmed.starts_with("```") {
			in_code_block = !in_code_block;
			writeln!(writer, "{}", line.dimmed())?;
			continue;
		}

		if in_code_block {
			writeln!(writer, "  {}", line.cyan())?;
			continue;
		}

		if let Some(heading) = strip_heading(trimmed) {
			writeln!(writer, "{}", heading.bold().yellow())?;
		} else if let Some(item) = trimmed.strip_prefix("- ") {
			let indent = &line[..line.len() - trimmed.len()];
			write!(writer, "{indent}{} ", "•".cyan())?;
			write_inline_markdown(writer, item)?;
			writeln!(writer)?;
		} else {
			write_inline_markdown(writer, line)?;
			writeln!(writer)?;
		}
	}

	Ok(())
}

fn strip_heading(trimmed: &str) -> Option<&str> {
	let hashes = trimmed.bytes().take_while(|byte| *byte == b'#').count();

	if hashes == 0 || hashes > 6 {
		return None;
	}

	trimmed[hashes..].strip_prefix(' ')
}

fn write_inline_markdown(writer: &mut impl Write, line: &str) -> io::Result<()> {
	let mut rest = line;

	while let Some(start) = rest.find('`') {
		let (before, after_open) = rest.split_at(start);
		writer.write_all(before.as_bytes())?;
		let after_open = &after_open[1..];

		if let Some(end) = after_open.find('`') {
			let (code, tail) = after_open.split_at(end);
			write!(writer, "{}", code.cyan())?;
			rest = &tail[1..];
		} else {
			writer.write_all(b"`")?;
			rest = after_open;
		}
	}

	writer.write_all(rest.as_bytes())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn render_table_matches_condensed_utf8_box_layout() {
		let rendered = render_table(
			&["Component", "Count"],
			&[
				vec!["Instructions".to_owned(), "1".to_owned()],
				vec!["Accounts".to_owned(), "0".to_owned()],
				vec!["PDAs".to_owned(), "0".to_owned()],
				vec!["Errors".to_owned(), "0".to_owned()],
			],
		);
		let expected = "\
┌──────────────┬───────┐
│ Component    ┆ Count │
╞══════════════╪═══════╡
│ Instructions ┆ 1     │
│ Accounts     ┆ 0     │
│ PDAs         ┆ 0     │
│ Errors       ┆ 0     │
└──────────────┴───────┘";
		assert_eq!(rendered, expected);
	}

	#[test]
	fn render_table_handles_empty_headers_and_short_rows() {
		assert_eq!(render_table(&[], &[]), "");
		let rendered = render_table(&["A", "B"], &[vec!["only".to_owned()]]);
		assert!(rendered.contains("│ only ┆   │"));
	}

	#[test]
	fn render_markdown_tty_styles_headings_code_and_lists() {
		let markdown = "# Title\r\n###### LevelSix\n  - Run `pina verify` now\n```bash\npina --version\n```\nAfterFence\nPlain `unclosed\n####### NotHeading\n";
		let mut buffer = Vec::new();
		render_markdown_tty(&mut buffer, markdown).unwrap();
		let text = String::from_utf8(buffer).unwrap();

		assert!(text.contains("Title"));
		assert!(text.contains("LevelSix"));
		assert!(!text.contains("###### LevelSix"));
		assert!(
			text.lines()
				.any(|line| line.starts_with("  ") && line.contains('•'))
		);
		assert!(text.contains("pina verify"));
		assert!(
			text.lines()
				.any(|line| line.starts_with("  ") && line.contains("pina --version"))
		);
		assert!(text.lines().any(|line| line == "AfterFence"));
		assert!(text.contains("Plain `unclosed"));
		assert!(text.contains("####### NotHeading"));
		assert!(!text.contains("# Title"));
	}
}
