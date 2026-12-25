//! Rejects HTML that is nested too deeply to process.

use html5ever::driver::parse_document;
use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Handle, NodeData, RcDom};

/// Browsers limit the depth of a page as well. Chrome uses the same value.
const MAX_DEPTH: usize = 512;

const CHUNK_BYTES: usize = 16 * 1024;

/// Whether elements are nested more than [`MAX_DEPTH`] deep.
///
/// Extracting an article and converting it to Markdown are recursive, so a small page with
/// thousands of nested elements would overflow the stack, which ends the whole process.
pub(super) fn is_too_deep(html: &str) -> bool {
    let mut parser = parse_document(RcDom::default(), Default::default());

    // Parsing gets slower with depth, so look at the open elements after each part
    let mut rest = html;
    while !rest.is_empty() {
        let mut end = rest.len().min(CHUNK_BYTES);
        while !rest.is_char_boundary(end) {
            end += 1;
        }
        let (chunk, after) = rest.split_at(end);
        parser.process(chunk.into());
        rest = after;

        let document = &parser.tokenizer.sink.sink.document;
        if last_branch_depth(document) > MAX_DEPTH {
            return true;
        }
    }

    let dom = parser.finish();
    let mut nodes = vec![(dom.document.clone(), 0)];
    while let Some((node, depth)) = nodes.pop() {
        if depth > MAX_DEPTH {
            return true;
        }
        nodes.extend(
            node.children
                .borrow()
                .iter()
                .map(|c| (c.clone(), depth + 1)),
        );
        if let NodeData::Element {
            template_contents, ..
        } = &node.data
        {
            nodes.extend(
                template_contents
                    .borrow()
                    .iter()
                    .map(|c| (c.clone(), depth + 1)),
            );
        }
    }
    false
}

fn last_branch_depth(document: &Handle) -> usize {
    let mut node = document.clone();
    let mut depth = 0;
    loop {
        let last = node.children.borrow().last().cloned();
        let Some(last) = last else {
            return depth;
        };
        node = last;
        depth += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ordinary_pages_are_accepted() {
        assert!(!is_too_deep(""));
        assert!(!is_too_deep("plain text"));
        // Many elements, unclosed paragraphs, and more than one chunk with split characters
        let item = "<div><p>é<p>é<ul><li>é<li>é</ul><svg><path/><path/></svg></div>x";
        assert!(!is_too_deep(&item.repeat(5000)));
        assert!(!is_too_deep(&"<div>".repeat(400)));
    }

    #[test]
    fn test_deep_pages_are_rejected() {
        assert!(is_too_deep(&"<div>".repeat(600)));
        assert!(is_too_deep(&"<div>".repeat(1_000_000)));
        // Closing tags that don't match
        assert!(is_too_deep(&"<x><div></x>".repeat(600)));
        // Deep content that is closed again, and content that is moved before the table
        let closed = format!("{}{}<p>end", "<b><i>".repeat(400), "</i></b>".repeat(400));
        assert!(is_too_deep(&closed));
        assert!(is_too_deep(&format!("<table>{}", "<div>".repeat(600))));
        assert!(is_too_deep(&format!("<template>{}", "<div>".repeat(600))));
    }
}
