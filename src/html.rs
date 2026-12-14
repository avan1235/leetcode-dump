use scraper::{ElementRef, Html, Node};

/// Converts LeetCode problem HTML into Markdown, matching Turndown's formatting
/// alongside `leetcode-dump`'s custom `pre` and `sup` rules.
pub fn html_to_markdown(html: &str) -> String {
    if html.trim().is_empty() {
        return String::new();
    }
    let fragment = Html::parse_fragment(html);
    let mut out = render_children(fragment.root_element(), ListCtx::None);
    out = collapse_excess_newlines(&out);
    out.trim().to_string()
}

#[derive(Debug, Clone, Copy)]
enum ListCtx {
    None,
    Unordered(usize),
    Ordered(usize),
}

impl ListCtx {
    fn depth(self) -> usize {
        match self {
            ListCtx::None => 0,
            ListCtx::Unordered(d) | ListCtx::Ordered(d) => d,
        }
    }
}

fn render_children(parent: ElementRef<'_>, list_ctx: ListCtx) -> String {
    let mut out = String::new();
    let mut item_index = 1usize;

    for child in parent.children() {
        match child.value() {
            Node::Text(t) => {
                let text = t.replace('\u{a0}', " ");
                if text.chars().all(|c| c.is_whitespace()) {
                    if text.contains('\n') {
                        continue;
                    }
                    if !out.is_empty() && !out.ends_with([' ', '\n', '\t']) {
                        out.push(' ');
                    }
                } else {
                    out.push_str(&normalize_inline_ws(&text));
                }
            }
            Node::Element(_) => {
                if let Some(el) = ElementRef::wrap(child) {
                    if el.value().name() == "li" {
                        out.push_str(&render_list_item(el, list_ctx, item_index));
                        item_index += 1;
                    } else {
                        out.push_str(&render_element(el, list_ctx));
                    }
                }
            }
            _ => {}
        }
    }

    out
}

fn render_element(el: ElementRef<'_>, list_ctx: ListCtx) -> String {
    let tag = el.value().name();
    match tag {
        "pre" => {
            let raw_text: String = el.text().collect();
            let escaped = raw_text.replace("```", "\\`\\`\\`");
            format!("\n\n```\n{}\n```\n\n", escaped.trim())
        }
        "sup" => {
            let inner = render_children(el, list_ctx);
            format!("^{}", inner.trim())
        }
        "sub" => {
            let inner = render_children(el, list_ctx);
            format!("_{}", inner.trim())
        }
        "code" => {
            let text = render_code_inner(el);
            let cleaned = text.replace('\u{a0}', " ");
            if cleaned.contains('`') {
                format!("`` {} ``", cleaned)
            } else {
                format!("`{}`", cleaned)
            }
        }
        "strong" | "b" => wrap_inline_marker(&render_children(el, list_ctx), "**"),
        "em" | "i" => wrap_inline_marker(&render_children(el, list_ctx), "_"),
        "p" | "div" => {
            let inner = render_children(el, list_ctx).trim().to_string();
            if inner.is_empty() {
                String::new()
            } else {
                format!("\n\n{inner}\n\n")
            }
        }
        "br" => "  \n".to_string(),
        "hr" => "\n\n* * *\n\n".to_string(),
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let level = tag[1..].parse::<usize>().unwrap_or(1);
            let inner = render_children(el, list_ctx).trim().to_string();
            if inner.is_empty() {
                String::new()
            } else {
                format!("\n\n{} {}\n\n", "#".repeat(level), inner)
            }
        }
        "blockquote" => {
            let inner = collapse_excess_newlines(&render_children(el, list_ctx));
            let quoted = inner
                .trim()
                .lines()
                .map(|line| {
                    if line.trim().is_empty() {
                        ">".to_string()
                    } else {
                        format!("> {line}")
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            format!("\n\n{quoted}\n\n")
        }
        "ul" => {
            let next_depth = list_ctx.depth() + 1;
            let body = render_children(el, ListCtx::Unordered(next_depth));
            if list_ctx.depth() == 0 {
                format!("\n\n{}\n\n", body.trim_end())
            } else {
                format!("\n{}", body.trim_end())
            }
        }
        "ol" => {
            let next_depth = list_ctx.depth() + 1;
            let body = render_children(el, ListCtx::Ordered(next_depth));
            if list_ctx.depth() == 0 {
                format!("\n\n{}\n\n", body.trim_end())
            } else {
                format!("\n{}", body.trim_end())
            }
        }
        "a" => {
            let text = render_children(el, list_ctx).trim().to_string();
            match el.value().attr("href") {
                Some(href) if !href.is_empty() => format!("[{text}]({href})"),
                _ => text,
            }
        }
        "img" => {
            let alt = el.value().attr("alt").unwrap_or("");
            let src = el.value().attr("src").unwrap_or("");
            if src.is_empty() {
                String::new()
            } else {
                format!("![{alt}]({src})")
            }
        }
        "table" => render_table(el),
        _ => render_children(el, list_ctx),
    }
}

fn render_list_item(el: ElementRef<'_>, list_ctx: ListCtx, index: usize) -> String {
    let indent = "    ".repeat(list_ctx.depth().saturating_sub(1));
    let marker = match list_ctx {
        ListCtx::Ordered(_) => format!("{index}.  "),
        _ => "*   ".to_string(),
    };
    let content = collapse_excess_newlines(&render_children(el, list_ctx));
    let trimmed = content.trim();
    let mut lines = trimmed.lines();
    let first = lines.next().unwrap_or("");
    let rest: Vec<String> = lines
        .map(|l| {
            if l.is_empty() {
                String::new()
            } else {
                format!("{indent}    {l}")
            }
        })
        .collect();
    if rest.is_empty() {
        format!("{indent}{marker}{first}\n")
    } else {
        format!("{indent}{marker}{first}\n{}\n", rest.join("\n"))
    }
}

fn render_table(table: ElementRef<'_>) -> String {
    let mut rows: Vec<Vec<String>> = Vec::new();
    for tr in table
        .descendants()
        .filter_map(ElementRef::wrap)
        .filter(|e| e.value().name() == "tr")
    {
        let cells: Vec<String> = tr
            .children()
            .filter_map(ElementRef::wrap)
            .filter(|e| matches!(e.value().name(), "th" | "td"))
            .map(|cell| {
                render_children(cell, ListCtx::None)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .replace('|', "\\|")
            })
            .collect();
        if !cells.is_empty() {
            rows.push(cells);
        }
    }
    if rows.is_empty() {
        return String::new();
    }
    let cols = rows.iter().map(Vec::len).max().unwrap_or(1);
    let mut md = String::from("\n\n");
    for (idx, row) in rows.into_iter().enumerate() {
        let mut padded = row;
        padded.resize(cols, String::new());
        md.push_str("| ");
        md.push_str(&padded.join(" | "));
        md.push_str(" |\n");
        if idx == 0 {
            md.push_str("| ");
            md.push_str(&vec!["---"; cols].join(" | "));
            md.push_str(" |\n");
        }
    }
    md.push('\n');
    md
}

fn wrap_inline_marker(content: &str, marker: &str) -> String {
    if content.trim().is_empty() {
        return content.to_string();
    }
    let leading_len = content.len() - content.trim_start().len();
    let trailing_len = content.len() - content.trim_end().len();
    let leading = &content[..leading_len];
    let trailing = &content[content.len() - trailing_len..];
    let core = content.trim();
    format!("{leading}{marker}{core}{marker}{trailing}")
}

fn normalize_inline_ws(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut prev_ws = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                result.push(' ');
                prev_ws = true;
            }
        } else {
            result.push(ch);
            prev_ws = false;
        }
    }
    result
}

fn collapse_excess_newlines(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut newline_run = 0usize;
    for line in input.split('\n') {
        let trimmed_end = line.trim_end_matches([' ', '\t', '\r']);
        let preserve_hard_break = line.ends_with("  ");
        if trimmed_end.is_empty() {
            newline_run += 1;
            if newline_run < 2 && !out.is_empty() {
                out.push('\n');
            }
        } else {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(trimmed_end);
            if preserve_hard_break {
                out.push_str("  ");
            }
            newline_run = 0;
        }
    }
    out
}

fn render_code_inner(el: ElementRef<'_>) -> String {
    let mut out = String::new();
    for child in el.children() {
        match child.value() {
            Node::Text(t) => out.push_str(t),
            Node::Element(_) => {
                if let Some(child_el) = ElementRef::wrap(child) {
                    match child_el.value().name() {
                        "sup" => {
                            let inner = render_code_inner(child_el);
                            out.push('^');
                            out.push_str(inner.trim());
                        }
                        "sub" => {
                            let inner = render_code_inner(child_el);
                            out.push('_');
                            out.push_str(inner.trim());
                        }
                        _ => out.push_str(&render_code_inner(child_el)),
                    }
                }
            }
            _ => {}
        }
    }
    out
}
