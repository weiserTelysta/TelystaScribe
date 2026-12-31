use roxmltree::Node;
use std::fmt::Write;

pub fn escape(text: &str) -> String {
    let mut output = String::new();
    for ch in text.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '\\' | '[' | ']' | '_' | '*' | '#' | '|' | '$' | '~' | '\u{60}' => {
                output.push('\\');
                output.push(ch);
            }
            _ => output.push(ch),
        }
    }
    output
}

pub fn chapter(body: &str) -> Result<String, String> {
    let wrapper = format!("<main xmlns:epub=\"http://www.idpf.org/2007/ops\">{body}</main>");
    let doc = roxmltree::Document::parse(&wrapper).map_err(|e| format!("章节内容无效。{e}"))?;
    let mut result = String::new();
    for node in doc.root_element().children().filter(Node::is_element) {
        write_block(node, &wrapper, &mut result);
    }
    Ok(result)
}

fn write_block(node: Node<'_, '_>, source: &str, output: &mut String) {
    let tag = node.tag_name().name();
    if let Some(id) = node.attribute("id") {
        writeln!(output, "<span id=\"{id}\"></span>\n").unwrap();
    }
    match tag {
        "span" => return,
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            output.push_str(&"#".repeat((tag.as_bytes()[1] - b'0') as usize));
            output.push(' ');
            inline(node, output);
        }
        "p" => {
            let start = output.len();
            inline(node, output);
            let digits = output[start..]
                .bytes()
                .take_while(u8::is_ascii_digit)
                .count();
            if digits > 0 && output[start + digits..].starts_with(". ") {
                output.insert(start + digits, '\\');
            }
        }
        "div" if node.attribute("class") == Some("poem") => {
            for (index, line) in node.children().filter(Node::is_element).enumerate() {
                if index > 0 {
                    output.push_str("  \n");
                }
                inline(line, output);
            }
        }
        "section" if node.attribute("class") == Some("footnotes") => {
            for child in node.children().filter(Node::is_element) {
                write_block(child, source, output);
            }
            return;
        }
        "aside" if node.attribute("class") == Some("footnote") => {
            let mut note = String::new();
            for child in node.children().filter(Node::is_element) {
                write_block(child, source, &mut note);
            }
            for line in note.trim_end().lines() {
                writeln!(output, "> {line}").unwrap();
            }
        }
        "div" if node.attribute("class") == Some("notes") => {
            let mut note = String::new();
            for child in node.children().filter(Node::is_element) {
                write_block(child, source, &mut note);
            }
            for line in note.trim_end().lines() {
                writeln!(output, "> {line}").unwrap();
            }
        }
        "figure" => {
            let caption = node
                .children()
                .find(|n| n.has_tag_name("figcaption"))
                .and_then(|n| n.text());
            if let Some(img) = node.children().find(|n| n.has_tag_name("img")) {
                write!(
                    output,
                    "![{}]({})",
                    escape(caption.unwrap_or("插图")),
                    img.attribute("src").unwrap_or("")
                )
                .unwrap();
                if let Some(text) = caption {
                    write!(output, "\n\n*{}*", escape(text)).unwrap();
                }
            }
        }
        // Tables with spans and nested lists retain their sanitized HTML.
        _ => output.push_str(&source[node.range()]),
    }
    output.push_str("\n\n");
}

fn inline(parent: Node<'_, '_>, output: &mut String) {
    for child in parent.children() {
        if child.is_text() {
            let text = child.text().unwrap_or("");
            let text = if output.ends_with("  \n") {
                text.strip_prefix('\n').unwrap_or(text)
            } else {
                text
            };
            output.push_str(&escape(text));
            continue;
        }
        match child.tag_name().name() {
            "br" => output.push_str("  \n"),
            "span" if child.has_attribute("id") => {
                write!(
                    output,
                    "<span id=\"{}\"></span>",
                    child.attribute("id").unwrap()
                )
                .unwrap();
            }
            "a" if child.attribute("class") == Some("footnote-backref") => {}
            "a" => {
                output.push('[');
                inline(child, output);
                write!(output, "]({})", child.attribute("href").unwrap_or("")).unwrap();
            }
            "img" => {
                write!(
                    output,
                    "![{}]({})",
                    escape(child.attribute("alt").unwrap_or("")),
                    child.attribute("src").unwrap_or("")
                )
                .unwrap();
            }
            "sup" | "em" | "strong" | "code" => {
                let tag = child.tag_name().name();
                write!(output, "<{tag}>").unwrap();
                inline(child, output);
                write!(output, "</{tag}>").unwrap();
            }
            _ => inline(child, output),
        }
    }
}
