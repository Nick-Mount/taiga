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

/// The most pictures that are shown behind a release. With more, nobody would see the last.
const MOST_PICTURES: usize = 4;

/// What a release says of itself.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Notes {
    /// Those at the very start, which are shown big, one after another.
    pub pictures: Vec<String>,
    /// The first paragraph, if there's one before anything else.
    pub blurb: Vec<Span>,
    pub rest: Vec<Block>,
}

pub fn read(text: &str) -> Notes {
    let mut notes = Notes::default();
    let mut blocks = blocks(text).into_iter().peekable();
    while let Some(block) = blocks.next_if(|block| matches!(block, Block::Picture(_))) {
        match block {
            Block::Picture(at) if notes.pictures.len() < MOST_PICTURES => notes.pictures.push(at),
            block => notes.rest.push(block),
        }
    }
    if let Some(Block::Text(spans)) = blocks.next_if(|block| matches!(block, Block::Text(_))) {
        notes.blurb = spans;
    }
    notes.rest.extend(blocks);
    notes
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
    fn notes_have_pictures_a_blurb_headings_and_lists() {
        let notes = read(
            "![Bears](https://a/1.png)\n![](https://a/2.png)\n\nBears are **here**.\n\n## New\n\n- Bears\n  - Cubs\n\
             - Ice, see [here](https://a.b)\n\n![](https://a/3.png)\nIt's cold\nout there.\n",
        );
        assert_eq!(notes.pictures, ["https://a/1.png", "https://a/2.png"]);
        assert_eq!(notes.blurb.iter().map(|span| span.is_strong).collect::<Vec<_>>(), [false, true, false]);
        let [heading, bears, cubs, Block::Item(0, ice), picture, Block::Text(cold)] = &notes.rest[..] else {
            panic!("{notes:?}")
        };
        assert_eq!(*heading, Block::Heading(plain("New")));
        assert_eq!([bears, cubs], [&Block::Item(0, plain("Bears")), &Block::Item(1, plain("Cubs"))]);
        assert_eq!(ice[1].link.as_deref(), Some("https://a.b"));
        assert_eq!(*picture, Block::Picture("https://a/3.png".into()));
        assert!(cold.iter().any(|span| span.text == "out there."));
    }

    #[test]
    fn only_so_many_pictures_are_big() {
        let notes = read(&("![](https://a/1.png)\n\n".repeat(6) + "Ice"));
        assert_eq!((notes.pictures.len(), notes.rest.len(), notes.blurb), (4, 2, plain("Ice")));
        // A list is no blurb.
        assert_eq!(read("- Bears\n\nIce").blurb, []);
    }

    #[test]
    fn pictures_pasted_on_github_are_shown_too() {
        let notes = read("<img width=\"9\" alt=\"a\" src=\"https://github.com/user-attachments/assets/1\" />\n\nIce");
        assert_eq!(notes.pictures, ["https://github.com/user-attachments/assets/1"]);
        assert_eq!(notes.blurb, plain("Ice"));
    }

    #[test]
    fn only_pictures_on_the_web_are_shown() {
        assert_eq!(read("![a](file:///etc/passwd)\n![b](http://a/b.png)\n<!-- hidden -->"), Notes::default());
    }
}
