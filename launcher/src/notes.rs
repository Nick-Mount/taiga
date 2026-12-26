//! Release notes, which are written in Markdown on GitHub.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

/// A bit of text that looks the same all along.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub is_strong: bool,
    pub link: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(Vec<Span>),
    Text(Vec<Span>),
    /// How deep it's in other lists, from 0.
    Item(usize, Vec<Span>),
    /// Where it is.
    Picture(String),
}

/// The big picture, if they start with one, and the rest.
pub fn read(text: &str) -> (Option<String>, Vec<Block>) {
    let mut blocks = blocks(text);
    let big = blocks.first().and_then(|block| if let Block::Picture(at) = block { Some(at.clone()) } else { None });
    if big.is_some() {
        blocks.remove(0);
    }
    (big, blocks)
}

#[derive(Default)]
struct Reader {
    blocks: Vec<Block>,
    spans: Vec<Span>,
    lists: usize,
    is_heading: bool,
    /// The next text starts an item of a list.
    starts_item: bool,
    strong: usize,
    link: Option<String>,
    /// In a picture, whose text isn't shown.
    in_picture: bool,
}

impl Reader {
    fn say(&mut self, text: &str) {
        if !self.in_picture {
            self.spans.push(Span { text: text.into(), is_strong: self.strong > 0, link: self.link.clone() });
        }
    }

    /// What's been said so far is a block.
    fn end(&mut self) {
        let spans = std::mem::take(&mut self.spans);
        if spans.iter().all(|span| span.text.trim().is_empty()) {
            return;
        }
        self.blocks.push(if self.is_heading {
            Block::Heading(spans)
        } else if std::mem::take(&mut self.starts_item) {
            Block::Item(self.lists.saturating_sub(1), spans)
        } else {
            Block::Text(spans)
        });
    }

    fn show(&mut self, picture: &str) {
        // Nothing on this computer, and nothing that others can see on the way.
        if picture.starts_with("https://") {
            self.end();
            self.blocks.push(Block::Picture(picture.into()));
        }
    }
}

fn blocks(text: &str) -> Vec<Block> {
    let mut reader = Reader::default();
    for event in Parser::new_ext(text, Options::ENABLE_STRIKETHROUGH) {
        match event {
            Event::Start(Tag::Heading { .. }) => {
                reader.end();
                reader.is_heading = true;
            }
            Event::End(TagEnd::Heading(_)) => {
                reader.end();
                reader.is_heading = false;
            }
            Event::Start(Tag::List(_)) => {
                reader.end();
                reader.lists += 1;
            }
            Event::End(TagEnd::List(_)) => reader.lists = reader.lists.saturating_sub(1),
            Event::Start(Tag::Item) => {
                reader.end();
                reader.starts_item = true;
            }
            Event::End(TagEnd::Item | TagEnd::Paragraph | TagEnd::CodeBlock) => reader.end(),
            Event::Start(Tag::Strong) => reader.strong += 1,
            Event::End(TagEnd::Strong) => reader.strong = reader.strong.saturating_sub(1),
            Event::Start(Tag::Link { dest_url, .. }) => {
                reader.link = Some(dest_url.to_string()).filter(|to| to.starts_with("https://"));
            }
            Event::End(TagEnd::Link) => reader.link = None,
            Event::Start(Tag::Image { dest_url, .. }) => {
                reader.show(&dest_url);
                reader.in_picture = true;
            }
            Event::End(TagEnd::Image) => reader.in_picture = false,
            Event::Text(text) | Event::Code(text) => reader.say(&text),
            Event::SoftBreak => reader.say(" "),
            Event::HardBreak => reader.say("\n"),
            // What GitHub makes of a picture that's pasted there.
            Event::Html(html) | Event::InlineHtml(html) => {
                if let Some(at) =
                    html.split_once("<img").and_then(|(_, tag)| tag.split_once("src=\"")?.1.split_once('"'))
                {
                    reader.show(at.0);
                }
            }
            _ => {}
        }
    }
    reader.end();
    reader.blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> Vec<Span> {
        vec![Span { text: text.into(), ..Span::default() }]
    }

    #[test]
    fn notes_have_headings_lists_and_pictures() {
        let (big, blocks) = read(
            "![Bears](https://example.org/bears.png)\n\n## New\n\n- Bears\n  - Cubs\n- **Ice** dragons, see [here](https://a.b)\n\n\
             ![](https://example.org/ice.png)\nIt's cold\nout there.\n",
        );
        assert_eq!(big.as_deref(), Some("https://example.org/bears.png"));
        assert_eq!(
            blocks[..3],
            [Block::Heading(plain("New")), Block::Item(0, plain("Bears")), Block::Item(1, plain("Cubs")),]
        );
        let Block::Item(0, spans) = &blocks[3] else { panic!("{blocks:?}") };
        assert!(spans[0].is_strong && !spans[1].is_strong && spans[2].link.as_deref() == Some("https://a.b"));
        assert_eq!(blocks[4], Block::Picture("https://example.org/ice.png".into()));
        assert!(matches!(&blocks[5], Block::Text(spans) if spans.iter().any(|s| s.text == "out there.")));
    }

    #[test]
    fn pictures_pasted_on_github_are_shown_too() {
        let (big, blocks) =
            read("<img width=\"9\" alt=\"a\" src=\"https://github.com/user-attachments/assets/1\" />\n\nIce");
        assert_eq!(big.as_deref(), Some("https://github.com/user-attachments/assets/1"));
        assert_eq!(blocks, [Block::Text(plain("Ice"))]);
    }

    #[test]
    fn only_pictures_on_the_web_are_shown() {
        assert_eq!(read("![a](file:///etc/passwd)\n![b](http://example.org/b.png)\n<!-- hidden -->"), (None, vec![]));
    }
}
