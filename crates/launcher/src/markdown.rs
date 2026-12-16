//! Small, dependency-free Markdown parser and GPUI renderer for update release notes.
//!
//! Release notes come from GitHub Releases (originally extracted from `CHANGELOG.md`), so they mix
//! plain prose with headings, lists, inline formatting, fenced code, blockquotes and GitHub's
//! `<details>/<summary>` disclosure blocks. This module turns that subset into styled GPUI elements
//! using only theme tokens. The parser is pure and covered by unit tests below.

use gpui_kit::component::{StyledExt as _, Theme, h_flex, v_flex};
use gpui_kit::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inline {
    Text(String),
    Bold(Vec<Inline>),
    Italic(Vec<Inline>),
    Code(String),
    Link { text: Vec<Inline>, url: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListBlock {
    pub ordered: bool,
    pub start: u64,
    pub items: Vec<ListItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListItem {
    pub text: Vec<Inline>,
    pub children: Vec<ListBlock>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Heading { level: u8, content: Vec<Inline> },
    Paragraph(Vec<Inline>),
    List(ListBlock),
    Blockquote(Vec<Block>),
    Code { language: String, lines: Vec<String> },
    ThematicBreak,
    Details { summary: Vec<Inline>, blocks: Vec<Block> },
}

// ── Parser ────────────────────────────────────────────────────────────────────────────────────

pub fn parse(source: &str) -> Vec<Block> {
    let normalized = source.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    parse_blocks(&lines)
}

fn parse_blocks(lines: &[&str]) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        // Fenced code block.
        if let Some((fence, language)) = fence_open(trimmed) {
            let mut code_lines = Vec::new();
            i += 1;
            while i < lines.len() {
                let candidate = lines[i].trim_start();
                if candidate.starts_with(&fence) {
                    i += 1;
                    break;
                }
                code_lines.push(lines[i].to_string());
                i += 1;
            }
            blocks.push(Block::Code {
                language,
                lines: code_lines,
            });
            continue;
        }
        // GitHub <details>/<summary> disclosure block.
        if find_ci(line, "<details").is_some() {
            if let Some((block, next)) = parse_details(lines, i) {
                blocks.push(block);
                i = next;
                continue;
            }
        }
        // ATX heading.
        if let Some((level, rest)) = heading(line) {
            blocks.push(Block::Heading {
                level,
                content: parse_inline(rest),
            });
            i += 1;
            continue;
        }
        // Thematic break.
        if is_thematic_break(trimmed) {
            blocks.push(Block::ThematicBreak);
            i += 1;
            continue;
        }
        // Blockquote (consecutive `>` lines, stripped and parsed recursively).
        if trimmed.starts_with('>') {
            let mut inner: Vec<&str> = Vec::new();
            while i < lines.len() {
                let current = lines[i].trim_start();
                if let Some(rest) = current.strip_prefix('>') {
                    let rest = rest.strip_prefix(' ').unwrap_or(rest);
                    inner.push(rest);
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(Block::Blockquote(parse_blocks(&inner)));
            continue;
        }
        // List.
        if list_marker(line).is_some() {
            let (list, next) = parse_list(lines, i);
            blocks.push(Block::List(list));
            i = next;
            continue;
        }
        // Paragraph: gather until a blank line or the start of another block.
        let mut paragraph = String::new();
        while i < lines.len() {
            let current = lines[i];
            let current_trimmed = current.trim();
            if current_trimmed.is_empty() {
                break;
            }
            if !paragraph.is_empty()
                && (fence_open(current_trimmed).is_some()
                    || find_ci(current, "<details").is_some()
                    || heading(current).is_some()
                    || is_thematic_break(current_trimmed)
                    || current_trimmed.starts_with('>')
                    || list_marker(current).is_some())
            {
                break;
            }
            if !paragraph.is_empty() {
                paragraph.push(' ');
            }
            paragraph.push_str(current_trimmed);
            i += 1;
        }
        if paragraph.is_empty() {
            i += 1;
        } else {
            blocks.push(Block::Paragraph(parse_inline(&paragraph)));
        }
    }
    blocks
}

fn fence_open(trimmed: &str) -> Option<(String, String)> {
    let fence_char = trimmed.chars().next()?;
    if fence_char != '`' && fence_char != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|ch| *ch == fence_char).count();
    if count < 3 {
        return None;
    }
    let fence: String = std::iter::repeat_n(fence_char, count).collect();
    let language = trimmed[count..].trim().to_string();
    Some((fence, language))
}

fn heading(line: &str) -> Option<(u8, &str)> {
    let trimmed = line.trim_start();
    let hashes = trimmed.chars().take_while(|ch| *ch == '#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = &trimmed[hashes..];
    if !rest.is_empty() && !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let mut content = rest.trim();
    // Optional closing sequence of '#'.
    let without_closing = content.trim_end_matches('#');
    if without_closing.len() != content.len()
        && (without_closing.is_empty() || without_closing.ends_with(char::is_whitespace))
    {
        content = without_closing.trim_end();
    }
    Some((hashes as u8, content))
}

fn is_thematic_break(trimmed: &str) -> bool {
    for marker in ['-', '*', '_'] {
        let count = trimmed.chars().filter(|ch| *ch == marker).count();
        if count >= 3 && trimmed.chars().all(|ch| ch == marker || ch == ' ' || ch == '\t') {
            return true;
        }
    }
    false
}

fn find_ci(haystack: &str, needle_ascii: &str) -> Option<usize> {
    let lower = haystack.to_ascii_lowercase();
    lower.find(&needle_ascii.to_ascii_lowercase())
}

fn strip_open_tags_ci(mut segment: String, tag: &str) -> String {
    let open = format!("<{tag}");
    while let Some(position) = find_ci(&segment, &open) {
        let Some(close) = segment[position..].find('>') else {
            break;
        };
        segment.replace_range(position..position + close + 1, "");
    }
    segment
}

/// Parses one `<details>` block starting at `start`. Handles `<summary>` inline with `<details>`,
/// on its own line, spanning lines, or absent; everything inside is parsed recursively as blocks.
fn parse_details(lines: &[&str], start: usize) -> Option<(Block, usize)> {
    let first = lines[start];
    let open = find_ci(first, "<details")?;
    let after_open = match first[open..].find('>') {
        Some(gt) => first[open + gt + 1..].to_string(),
        None => String::new(),
    };
    let mut summary = String::new();
    let mut inner: Vec<String> = Vec::new();
    let mut in_summary = false;
    let mut current = after_open;
    let mut index = start;
    loop {
        let mut segment = std::mem::take(&mut current);
        loop {
            if in_summary {
                if let Some(end) = find_ci(&segment, "</summary>") {
                    if !summary.is_empty() {
                        summary.push(' ');
                    }
                    summary.push_str(segment[..end].trim());
                    segment = segment[end + "</summary>".len()..]
                        .trim_start()
                        .to_string();
                    in_summary = false;
                    continue;
                }
                if !summary.is_empty() && !segment.trim().is_empty() {
                    summary.push(' ');
                }
                summary.push_str(segment.trim());
                segment.clear();
                break;
            }
            if let Some(position) = find_ci(&segment, "<summary") {
                let before = segment[..position].trim();
                if !before.is_empty() {
                    inner.push(before.to_string());
                }
                let tag = &segment[position..];
                if let Some(gt) = tag.find('>') {
                    let after_tag = &tag[gt + 1..];
                    if let Some(end) = find_ci(after_tag, "</summary>") {
                        summary.push_str(after_tag[..end].trim());
                        segment = after_tag[end + "</summary>".len()..]
                            .trim_start()
                            .to_string();
                        continue;
                    }
                    summary.push_str(after_tag.trim());
                    in_summary = true;
                    segment.clear();
                    break;
                }
                in_summary = true;
                segment.clear();
                break;
            }
            break;
        }
        let mut cleaned = strip_open_tags_ci(segment, "details");
        if let Some(end) = find_ci(&cleaned, "</details>") {
            let before = cleaned[..end].trim().to_string();
            if !before.is_empty() {
                inner.push(before);
            }
            index += 1;
            break;
        }
        cleaned = cleaned.trim().to_string();
        if !cleaned.is_empty() {
            inner.push(cleaned);
        }
        index += 1;
        if index >= lines.len() {
            break;
        }
        current = lines[index].to_string();
    }
    let inner_refs: Vec<&str> = inner.iter().map(String::as_str).collect();
    let blocks = parse_blocks(&inner_refs);
    let summary = parse_inline(summary.trim());
    Some((Block::Details { summary, blocks }, index))
}

struct RawItem {
    text: String,
    children: Vec<ListBlock>,
}

struct Marker {
    indent: usize,
    ordered: bool,
    number: u64,
    rest: String,
}

fn list_marker(line: &str) -> Option<Marker> {
    let mut indent = 0usize;
    let mut byte_index = 0usize;
    for ch in line.chars() {
        match ch {
            ' ' => {
                indent += 1;
                byte_index += 1;
            }
            '\t' => {
                indent += 4;
                byte_index += 1;
            }
            _ => break,
        }
    }
    let rest = &line[byte_index..];
    for bullet in ["- ", "* ", "+ "] {
        if let Some(after) = rest.strip_prefix(bullet) {
            return Some(Marker {
                indent,
                ordered: false,
                number: 0,
                rest: after.trim_start().to_string(),
            });
        }
    }
    if rest == "-" || rest == "*" || rest == "+" {
        return Some(Marker {
            indent,
            ordered: false,
            number: 0,
            rest: String::new(),
        });
    }
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && digits <= 9 {
        let after_digits = &rest[digits..];
        for delimiter in ['.', ')'] {
            if let Some(after) = after_digits.strip_prefix(delimiter) {
                if after.is_empty() || after.starts_with(' ') || after.starts_with('\t') {
                    let number = rest[..digits].parse::<u64>().unwrap_or(1);
                    return Some(Marker {
                        indent,
                        ordered: true,
                        number,
                        rest: after.trim_start().to_string(),
                    });
                }
            }
        }
    }
    None
}

fn parse_list(lines: &[&str], start: usize) -> (ListBlock, usize) {
    let first = list_marker(lines[start]).expect("parse_list requires a list marker");
    let base_indent = first.indent;
    let ordered = first.ordered;
    let start_number = first.number;
    let mut raw_items: Vec<RawItem> = Vec::new();
    let mut i = start;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            // A blank line ends the list unless the next non-blank line is another list item
            // indented at or deeper than this list's base indentation.
            let mut probe = i + 1;
            while probe < lines.len() && lines[probe].trim().is_empty() {
                probe += 1;
            }
            if probe >= lines.len() {
                i = probe;
                break;
            }
            match list_marker(lines[probe]) {
                Some(marker) if marker.indent >= base_indent => {
                    i = probe;
                    continue;
                }
                _ => break,
            }
        }
        if let Some(marker) = list_marker(line) {
            if marker.indent > base_indent {
                // Nested list belonging to the most recent item.
                if let Some(last) = raw_items.last_mut() {
                    let (child, next) = parse_list(lines, i);
                    last.children.push(child);
                    i = next;
                    continue;
                }
                // Deeper marker with no parent item: treat as a new top-level item.
            } else if marker.indent < base_indent || marker.ordered != ordered {
                break;
            }
            raw_items.push(RawItem {
                text: marker.rest,
                children: Vec::new(),
            });
            i += 1;
            continue;
        }
        // Indented continuation text for the current item.
        let indent = line.chars().take_while(|ch| *ch == ' ' || *ch == '\t').count();
        if indent > base_indent || lines[i].starts_with(' ') || lines[i].starts_with('\t') {
            if let Some(last) = raw_items.last_mut() {
                if !last.text.is_empty() {
                    last.text.push(' ');
                }
                last.text.push_str(trimmed);
                i += 1;
                continue;
            }
        }
        break;
    }
    if raw_items.is_empty() {
        // Defensive fallback: consume the marker line as a single empty item.
        raw_items.push(RawItem {
            text: first.rest,
            children: Vec::new(),
        });
        i = start + 1;
    }
    let items = raw_items
        .into_iter()
        .map(|raw| ListItem {
            text: parse_inline(&raw.text),
            children: raw.children,
        })
        .collect();
    (
        ListBlock {
            ordered,
            start: if ordered { start_number } else { 1 },
            items,
        },
        i,
    )
}

/// CommonMark-style intraword rule for `_`: an underscore only opens emphasis at a word boundary,
/// so identifiers such as `auto_install_updates` stay literal in release notes.
fn underscore_can_open(text: &str, index: usize) -> bool {
    match text[..index].chars().next_back() {
        Some(previous) => !previous.is_alphanumeric(),
        None => true,
    }
}

/// Finds a closing underscore run whose following character is not alphanumeric.
fn find_underscore_close(text: &str, from: usize, marker: &str) -> Option<usize> {
    let mut search = from;
    while let Some(relative) = text[search..].find(marker) {
        let end = search + relative;
        let followed_by_word = text[end + marker.len()..]
            .chars()
            .next()
            .is_some_and(|next| next.is_alphanumeric());
        if !followed_by_word {
            return Some(end);
        }
        search = end + marker.len();
    }
    None
}

pub fn parse_inline(text: &str) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    let mut buffer = String::new();
    let mut i = 0usize;
    while i < text.len() {
        let ch = text[i..].chars().next().unwrap_or('\0');
        let ch_len = ch.len_utf8();
        match ch {
            '\\' => {
                if let Some(next) = text[i + ch_len..].chars().next() {
                    if matches!(
                        next,
                        '\\' | '`'
                            | '*'
                            | '_'
                            | '['
                            | ']'
                            | '('
                            | ')'
                            | '#'
                            | '-'
                            | '+'
                            | '.'
                            | '!'
                            | '>'
                    ) {
                        buffer.push(next);
                        i += ch_len + next.len_utf8();
                        continue;
                    }
                }
                buffer.push('\\');
                i += ch_len;
            }
            '`' => {
                if let Some(rel_end) = text[i + 1..].find('`') {
                    let end = i + 1 + rel_end;
                    let code = &text[i + 1..end];
                    if !code.is_empty() {
                        flush_text(&mut out, &mut buffer);
                        out.push(Inline::Code(code.to_string()));
                        i = end + 1;
                        continue;
                    }
                }
                buffer.push('`');
                i += ch_len;
            }
            '*' | '_' => {
                let marker = if ch == '*' { '*' } else { '_' };
                let underscore = ch == '_';
                if underscore && !underscore_can_open(text, i) {
                    buffer.push(ch);
                    i += ch_len;
                    continue;
                }
                let triple: String = std::iter::repeat_n(marker, 3).collect();
                if text[i..].starts_with(&triple) {
                    let closing = if underscore {
                        find_underscore_close(text, i + 3, &triple)
                    } else {
                        text[i + 3..].find(&triple).map(|rel| i + 3 + rel)
                    };
                    if let Some(end) = closing {
                        let inner = &text[i + 3..end];
                        if !inner.is_empty() {
                            flush_text(&mut out, &mut buffer);
                            out.push(Inline::Bold(vec![Inline::Italic(parse_inline(inner))]));
                            i = end + 3;
                            continue;
                        }
                    }
                }
                let double: String = std::iter::repeat_n(marker, 2).collect();
                if text[i..].starts_with(&double) {
                    let closing = if underscore {
                        find_underscore_close(text, i + 2, &double)
                    } else {
                        text[i + 2..].find(&double).map(|rel| i + 2 + rel)
                    };
                    if let Some(end) = closing {
                        let inner = &text[i + 2..end];
                        if !inner.is_empty() {
                            flush_text(&mut out, &mut buffer);
                            out.push(Inline::Bold(parse_inline(inner)));
                            i = end + 2;
                            continue;
                        }
                    }
                }
                let closing = if underscore {
                    find_underscore_close(text, i + ch_len, &marker.to_string())
                } else {
                    text[i + ch_len..]
                        .find(marker)
                        .map(|rel| i + ch_len + rel)
                };
                if let Some(end) = closing {
                    let inner = &text[i + ch_len..end];
                    if !inner.is_empty() {
                        flush_text(&mut out, &mut buffer);
                        out.push(Inline::Italic(parse_inline(inner)));
                        i = end + ch_len;
                        continue;
                    }
                }
                buffer.push(ch);
                i += ch_len;
            }
            '[' => {
                if let Some(rel_bracket) = text[i + 1..].find(']') {
                    let label_end = i + 1 + rel_bracket;
                    let after = &text[label_end + 1..];
                    if let Some(after_paren) = after.strip_prefix('(') {
                        if let Some(paren_end) = after_paren.find(')') {
                            let label = &text[i + 1..label_end];
                            let raw_url = after_paren[..paren_end].trim();
                            let url = raw_url
                                .split_whitespace()
                                .next()
                                .unwrap_or("")
                                .trim_matches(|ch| ch == '<' || ch == '>');
                            if !label.is_empty() && !url.is_empty() {
                                flush_text(&mut out, &mut buffer);
                                out.push(Inline::Link {
                                    text: parse_inline(label),
                                    url: url.to_string(),
                                });
                                i = label_end + 1 + 1 + paren_end + 1;
                                continue;
                            }
                        }
                    }
                }
                buffer.push('[');
                i += ch_len;
            }
            '<' => {
                if let Some(rel_end) = text[i + 1..].find('>') {
                    let inner = &text[i + 1..i + 1 + rel_end];
                    if inner.starts_with("http://") || inner.starts_with("https://") {
                        flush_text(&mut out, &mut buffer);
                        out.push(Inline::Link {
                            text: vec![Inline::Text(inner.to_string())],
                            url: inner.to_string(),
                        });
                        i = i + 1 + rel_end + 1;
                        continue;
                    }
                }
                buffer.push('<');
                i += ch_len;
            }
            _ => {
                buffer.push(ch);
                i += ch_len;
            }
        }
    }
    flush_text(&mut out, &mut buffer);
    out
}

fn flush_text(out: &mut Vec<Inline>, buffer: &mut String) {
    if !buffer.is_empty() {
        out.push(Inline::Text(std::mem::take(buffer)));
    }
}

// ── Renderer ──────────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Default)]
struct RunStyle {
    bold: bool,
    italic: bool,
    code: bool,
    link: bool,
}

fn styled_inlines(inlines: &[Inline], theme: &Theme) -> StyledText {
    let mut text = String::new();
    let mut highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
    let mut code_ranges: Vec<std::ops::Range<usize>> = Vec::new();
    flatten_inlines(
        inlines,
        RunStyle::default(),
        theme,
        &mut text,
        &mut highlights,
        &mut code_ranges,
    );
    let mut styled = StyledText::new(text);
    if !highlights.is_empty() {
        styled = styled.with_highlights(highlights);
    }
    if !code_ranges.is_empty() {
        styled = styled.with_font_family_overrides(
            code_ranges
                .into_iter()
                .map(|range| (range, SharedString::from("Consolas"))),
        );
    }
    styled
}

fn flatten_inlines(
    inlines: &[Inline],
    style: RunStyle,
    theme: &Theme,
    text: &mut String,
    highlights: &mut Vec<(std::ops::Range<usize>, HighlightStyle)>,
    code_ranges: &mut Vec<std::ops::Range<usize>>,
) {
    for inline in inlines {
        match inline {
            Inline::Text(value) => {
                push_run(
                    value,
                    style,
                    theme,
                    text,
                    highlights,
                    code_ranges,
                );
            }
            Inline::Bold(children) => flatten_inlines(
                children,
                RunStyle { bold: true, ..style },
                theme,
                text,
                highlights,
                code_ranges,
            ),
            Inline::Italic(children) => flatten_inlines(
                children,
                RunStyle {
                    italic: true,
                    ..style
                },
                theme,
                text,
                highlights,
                code_ranges,
            ),
            Inline::Code(code) => {
                push_run(
                    code,
                    RunStyle { code: true, ..style },
                    theme,
                    text,
                    highlights,
                    code_ranges,
                );
            }
            Inline::Link { text: label, .. } => flatten_inlines(
                label,
                RunStyle { link: true, ..style },
                theme,
                text,
                highlights,
                code_ranges,
            ),
        }
    }
}

fn push_run(
    value: &str,
    style: RunStyle,
    theme: &Theme,
    text: &mut String,
    highlights: &mut Vec<(std::ops::Range<usize>, HighlightStyle)>,
    code_ranges: &mut Vec<std::ops::Range<usize>>,
) {
    if value.is_empty() {
        return;
    }
    let start = text.len();
    text.push_str(value);
    let end = text.len();
    if !(style.bold || style.italic || style.code || style.link) {
        return;
    }
    let mut highlight = HighlightStyle::default();
    if style.bold {
        highlight.font_weight = Some(FontWeight::BOLD);
    }
    if style.italic {
        highlight.font_style = Some(FontStyle::Italic);
    }
    if style.code {
        highlight.background_color = Some(theme.secondary);
        highlight.color = Some(theme.foreground);
        code_ranges.push(start..end);
    }
    if style.link {
        highlight.color = Some(theme.primary);
        highlight.underline = Some(UnderlineStyle {
            thickness: px(1.),
            color: Some(theme.primary),
            wavy: false,
        });
    }
    highlights.push((start..end, highlight));
}

/// Renders Markdown release notes into a vertical column using theme tokens.
pub fn render_markdown(source: &str, theme: &Theme) -> AnyElement {
    let blocks = parse(source);
    if blocks.is_empty() {
        return div().into_any_element();
    }
    v_flex()
        .w_full()
        .gap(rems(0.5))
        .children(render_blocks(&blocks, theme, false))
        .into_any_element()
}

fn render_blocks(blocks: &[Block], theme: &Theme, muted: bool) -> Vec<AnyElement> {
    blocks
        .iter()
        .map(|block| render_block(block, theme, muted))
        .collect()
}

fn render_block(block: &Block, theme: &Theme, muted: bool) -> AnyElement {
    let fg = if muted {
        theme.muted_foreground
    } else {
        theme.foreground
    };
    match block {
        Block::Heading { level, content } => {
            let size = match level {
                1 => 1.125,
                2 => 1.0,
                3 => 0.9375,
                _ => 0.875,
            };
            div()
                .w_full()
                .whitespace_normal()
                .text_size(rems(size))
                .font_bold()
                .text_color(fg)
                .child(styled_inlines(content, theme))
                .into_any_element()
        }
        Block::Paragraph(content) => div()
            .w_full()
            .whitespace_normal()
            .text_size(rems(0.875))
            .line_height(relative(1.35))
            .text_color(fg)
            .child(styled_inlines(content, theme))
            .into_any_element(),
        Block::List(list) => render_list(list, theme, muted),
        Block::Blockquote(inner) => v_flex()
            .w_full()
            .pl(rems(0.75))
            .py(rems(0.125))
            .border_l_2()
            .border_color(theme.primary.opacity(0.45))
            .gap(rems(0.375))
            .children(render_blocks(inner, theme, true))
            .into_any_element(),
        Block::Code { lines, .. } => {
            let mut column = v_flex().w_full().gap(rems(0.0625));
            if lines.is_empty() {
                column = column.child(code_line(" ", fg));
            } else {
                for line in lines {
                    let text = if line.is_empty() { " " } else { line.as_str() };
                    column = column.child(code_line(text, fg));
                }
            }
            column
                .p(rems(0.625))
                .rounded(theme.radius)
                .bg(theme.secondary)
                .border_1()
                .border_color(theme.border)
                .into_any_element()
        }
        Block::ThematicBreak => div()
            .w_full()
            .h(px(1.))
            .bg(theme.border)
            .my(rems(0.25))
            .into_any_element(),
        Block::Details { summary, blocks } => {
            let mut column = v_flex().w_full().gap(rems(0.375));
            if !summary.is_empty() {
                column = column.child(
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap_2()
                        .child(
                            div()
                                .flex_none()
                                .text_sm()
                                .text_color(theme.primary)
                                .child("▸"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_normal()
                                .text_size(rems(0.875))
                                .font_semibold()
                                .text_color(fg)
                                .child(styled_inlines(summary, theme)),
                        ),
                );
            }
            if !blocks.is_empty() {
                column = column.child(
                    v_flex()
                        .w_full()
                        .pl(rems(0.75))
                        .gap(rems(0.375))
                        .children(render_blocks(blocks, theme, muted)),
                );
            }
            column.into_any_element()
        }
    }
}

fn code_line(text: &str, color: Hsla) -> AnyElement {
    div()
        .whitespace_normal()
        .text_size(rems(0.8125))
        .font_family("Consolas")
        .text_color(color)
        .child(text.to_string())
        .into_any_element()
}

fn render_list(list: &ListBlock, theme: &Theme, muted: bool) -> AnyElement {
    let fg = if muted {
        theme.muted_foreground
    } else {
        theme.foreground
    };
    let mut column = v_flex().w_full().gap(rems(0.1875));
    for (index, item) in list.items.iter().enumerate() {
        let marker: AnyElement = if list.ordered {
            div()
                .w(rems(1.5))
                .flex_none()
                .text_size(rems(0.875))
                .line_height(relative(1.35))
                .text_color(theme.muted_foreground)
                .child(format!("{}.", list.start + index as u64))
                .into_any_element()
        } else {
            div()
                .w(rems(1.0))
                .flex_none()
                .flex()
                .justify_center()
                .pt(rems(0.375))
                .child(div().size(px(5.)).rounded_full().bg(theme.muted_foreground))
                .into_any_element()
        };
        let mut item_body = v_flex().flex_1().min_w_0().gap(rems(0.1875));
        if !item.text.is_empty() {
            item_body = item_body.child(
                div()
                    .w_full()
                    .whitespace_normal()
                    .text_size(rems(0.875))
                    .line_height(relative(1.35))
                    .text_color(fg)
                    .child(styled_inlines(&item.text, theme)),
            );
        }
        for child in &item.children {
            item_body = item_body.child(render_list(child, theme, muted));
        }
        column = column.child(
            h_flex()
                .w_full()
                .items_start()
                .child(marker)
                .child(item_body),
        );
    }
    column.into_any_element()
}

#[cfg(test)]
mod tests {
    // Import only the parser types: `super::*` would also pull in `gpui_kit::*`'s `test` attribute
    // macro, which shadows the built-in `#[test]` here.
    use super::{Block, Inline, parse, parse_inline};

    fn plain_text(inlines: &[Inline]) -> String {
        let mut out = String::new();
        for inline in inlines {
            match inline {
                Inline::Text(text) | Inline::Code(text) => out.push_str(text),
                Inline::Bold(children) | Inline::Italic(children) => {
                    out.push_str(&plain_text(children));
                }
                Inline::Link { text, .. } => out.push_str(&plain_text(text)),
            }
        }
        out
    }

    #[test]
    fn plain_text_becomes_one_paragraph() {
        let blocks = parse("Hello world.\nSecond line.");
        assert_eq!(blocks.len(), 1);
        match &blocks[0] {
            Block::Paragraph(inlines) => assert_eq!(plain_text(inlines), "Hello world. Second line."),
            other => panic!("unexpected block: {other:?}"),
        }
    }

    #[test]
    fn headings_and_horizontal_rules() {
        let blocks = parse("# Title\n\nIntro\n\n## Section\n\n---\n\nEnd");
        assert!(matches!(&blocks[0], Block::Heading { level: 1, content } if plain_text(content) == "Title"));
        assert!(matches!(&blocks[1], Block::Paragraph(_)));
        assert!(matches!(&blocks[2], Block::Heading { level: 2, content } if plain_text(content) == "Section"));
        assert_eq!(blocks[3], Block::ThematicBreak);
        assert!(matches!(&blocks[4], Block::Paragraph(_)));
    }

    #[test]
    fn inline_bold_italic_code_and_links() {
        let inline = parse_inline("Use **bold**, *italic*, ***both***, `code` and [docs](https://example.com).");
        assert!(inline.iter().any(|part| matches!(part, Inline::Bold(children) if plain_text(children) == "bold")));
        assert!(inline.iter().any(|part| matches!(part, Inline::Italic(children) if plain_text(children) == "italic")));
        assert!(inline.iter().any(|part| matches!(part, Inline::Bold(children) if matches!(children.first(), Some(Inline::Italic(inner)) if plain_text(inner) == "both"))));
        assert!(inline.iter().any(|part| matches!(part, Inline::Code(code) if code == "code")));
        assert!(inline.iter().any(|part| matches!(part, Inline::Link { text, url } if plain_text(text) == "docs" && url == "https://example.com")));
    }

    #[test]
    fn nested_bullets_and_ordered_lists() {
        let blocks = parse("- Parent\n  - Child\n    - Grandchild\n- Second\n\n1. First\n2. Second");
        assert_eq!(blocks.len(), 2);
        let (bullets, ordered) = match (&blocks[0], &blocks[1]) {
            (Block::List(a), Block::List(b)) => (a, b),
            other => panic!("unexpected blocks: {other:?}"),
        };
        assert!(!bullets.ordered);
        assert_eq!(bullets.items.len(), 2);
        assert_eq!(plain_text(&bullets.items[0].text), "Parent");
        assert_eq!(bullets.items[0].children.len(), 1);
        let child = &bullets.items[0].children[0];
        assert_eq!(child.items.len(), 1);
        assert_eq!(plain_text(&child.items[0].text), "Child");
        assert_eq!(child.items[0].children.len(), 1);
        assert_eq!(plain_text(&child.items[0].children[0].items[0].text), "Grandchild");
        assert!(ordered.ordered);
        assert_eq!(ordered.start, 1);
        assert_eq!(ordered.items.len(), 2);
        assert_eq!(plain_text(&ordered.items[1].text), "Second");
    }

    #[test]
    fn underscores_inside_identifiers_stay_literal() {
        let inline = parse_inline("Field auto_install_updates is gone; _true_ emphasis works.");
        assert_eq!(
            plain_text(&inline),
            "Field auto_install_updates is gone; true emphasis works."
        );
        let mut saw_italic = false;
        for part in &inline {
            if let Inline::Italic(children) = part {
                if plain_text(children) == "true" {
                    saw_italic = true;
                }
            }
        }
        assert!(saw_italic);
    }

    #[test]
    fn blockquote_and_fenced_code() {
        let blocks = parse("> Quoted **text**\n> still quoted\n\n```rust\nfn main() {}\n```");
        assert!(matches!(&blocks[0], Block::Blockquote(inner) if matches!(inner.first(), Some(Block::Paragraph(_)))));
        match &blocks[1] {
            Block::Code { language, lines } => {
                assert_eq!(language, "rust");
                assert_eq!(lines, &vec!["fn main() {}".to_string()]);
            }
            other => panic!("unexpected block: {other:?}"),
        }
    }

    #[test]
    fn details_summary_blocks_are_parsed_cleanly() {
        let blocks = parse("<details>\n<summary>What's new</summary>\n\n### Fixed\n\n- A bug\n\n</details>\n\nAfter.");
        assert_eq!(blocks.len(), 2);
        let (summary, inner) = match &blocks[0] {
            Block::Details { summary, blocks } => (summary, blocks),
            other => panic!("unexpected details: {other:?}"),
        };
        assert_eq!(plain_text(summary), "What's new");
        let mut saw_heading = false;
        let mut saw_list = false;
        for block in inner {
            match block {
                Block::Heading { level, content } => {
                    assert_eq!(*level, 3);
                    assert_eq!(plain_text(content), "Fixed");
                    saw_heading = true;
                }
                Block::List(list) => {
                    assert_eq!(list.items.len(), 1);
                    saw_list = true;
                }
                _ => {}
            }
        }
        assert!(saw_heading && saw_list);
        match &blocks[1] {
            Block::Paragraph(inlines) => assert_eq!(plain_text(inlines), "After."),
            other => panic!("unexpected tail: {other:?}"),
        }
        // Inline <details><summary>…</summary>…</details> on one line.
        let inline = parse("<details><summary>Title</summary>Body text</details>");
        match &inline[0] {
            Block::Details { summary, blocks } => {
                assert_eq!(plain_text(summary), "Title");
                match blocks.first() {
                    Some(Block::Paragraph(text)) => assert_eq!(plain_text(text), "Body text"),
                    other => panic!("unexpected inline details content: {other:?}"),
                }
            }
            other => panic!("unexpected inline details: {other:?}"),
        }
        // Details without summary still render their inner notes as normal blocks.
        let no_summary = parse("<details>\n\nPlain note inside.\n\n</details>");
        match &no_summary[0] {
            Block::Details { summary, blocks } => {
                assert!(summary.is_empty());
                match blocks.first() {
                    Some(Block::Paragraph(text)) => assert_eq!(plain_text(text), "Plain note inside."),
                    other => panic!("unexpected no-summary content: {other:?}"),
                }
            }
            other => panic!("unexpected no-summary details: {other:?}"),
        }
    }
}
