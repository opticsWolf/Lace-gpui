use super::*;

use gpui::{Entity, TestAppContext};

use crate::text::node::BlockNode;

#[gpui::test]
fn markdown_mordant_without_feature_renders_plain_text(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let source = "**bold** and `code`";
    let state: Entity<TextViewState> =
        cx.update(|cx| cx.new(|cx| TextViewState::markdown_mordant(source, cx)));
    cx.run_until_parked();
    state.read_with(cx, |state, _| {
        assert_eq!(state.source().as_str(), source);
        let BlockNode::Paragraph(paragraph) = &state.parsed_content.document.blocks[0] else {
            panic!("expected a plain-text paragraph, got {:?}", state.parsed_content.document.blocks);
        };
        assert_eq!(paragraph.text(), source);
        assert!(paragraph
            .children
            .iter()
            .all(|node| node.mark_runs().is_empty()));
    });
}
