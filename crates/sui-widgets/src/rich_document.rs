use std::{
    collections::HashMap,
    fmt,
    ops::Range,
    sync::{Arc, Mutex, MutexGuard},
};

use pulldown_cmark::{
    CodeBlockKind, Event as MarkdownEvent, HeadingLevel, Options, Parser, Tag, TagEnd,
};
use sui_reactive::{Observable, Observer, Signal, SourceId, Subscription};

mod style;
mod view;

pub use style::{RichDocumentStyle, RichHeadingStyle, RichSpanStyle};
pub use view::{
    RichDocumentRenderContext, RichDocumentRendererRegistry, RichDocumentView,
    RichDocumentViewState,
};

/// Stable identity for a block in a [`RichDocumentModel`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RichBlockId(u64);

impl RichBlockId {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for RichBlockId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RichInlineStyle {
    pub strong: bool,
    pub emphasis: bool,
    pub strikethrough: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichLink {
    pub destination: String,
    pub title: Option<String>,
}

impl RichLink {
    pub fn new(destination: impl Into<String>) -> Self {
        Self {
            destination: destination.into(),
            title: None,
        }
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichInlineImage {
    pub source: String,
    pub alt: String,
    pub title: Option<String>,
}

impl RichInlineImage {
    pub fn new(source: impl Into<String>, alt: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            alt: alt.into(),
            title: None,
        }
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RichInlineKind {
    Text,
    Code,
    Link(RichLink),
    Image(RichInlineImage),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichDocumentSpan {
    pub text: String,
    pub source_range: Range<usize>,
    pub style: RichInlineStyle,
    pub kind: RichInlineKind,
}

impl RichDocumentSpan {
    pub fn text(text: impl Into<String>, source_range: Range<usize>) -> Self {
        Self {
            text: text.into(),
            source_range,
            style: RichInlineStyle::default(),
            kind: RichInlineKind::Text,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichListItem {
    pub source_range: Range<usize>,
    pub spans: Vec<RichDocumentSpan>,
    pub checked: Option<bool>,
    /// How deep the item is nested: 0 for an item of the list itself, 1 for
    /// an item of a list inside one of its items, and so on.
    pub depth: usize,
    /// The item's number in an ordered list. `None` in a bulleted list and
    /// for a task item, which shows its checkbox instead.
    pub number: Option<u64>,
}

/// How a table column sets its cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RichTableAlignment {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichTableCell {
    pub spans: Vec<RichDocumentSpan>,
}

impl RichTableCell {
    pub fn plain_text(&self) -> String {
        spans_plain_text(&self.spans)
    }
}

/// A Markdown table: one header row, and the rows under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichTable {
    /// One entry per column.
    pub alignments: Vec<RichTableAlignment>,
    pub header: Vec<RichTableCell>,
    pub rows: Vec<Vec<RichTableCell>>,
}

impl RichTable {
    /// The header row followed by the body rows.
    pub fn all_rows(&self) -> impl Iterator<Item = &[RichTableCell]> {
        std::iter::once(self.header.as_slice()).chain(self.rows.iter().map(Vec::as_slice))
    }
}

impl RichListItem {
    pub fn plain_text(&self) -> String {
        spans_plain_text(&self.spans)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RichDocumentStatus {
    #[default]
    Neutral,
    Pending,
    Running,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichAttachment {
    pub name: String,
    pub media_type: Option<String>,
    pub source: Option<String>,
    pub size_bytes: Option<u64>,
    pub description: Option<String>,
}

impl RichAttachment {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            media_type: None,
            source: None,
            size_bytes: None,
            description: None,
        }
    }
}

/// Application-defined structured block rendered through a registry entry.
///
/// `renderer` is an architecture-neutral dispatch key such as `tool-call`,
/// `diff`, or `operation-log`. The fallback renderer remains usable when an
/// application does not register a specialized widget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichExtensionBlock {
    pub renderer: String,
    pub title: String,
    pub summary: Option<String>,
    pub body: String,
    pub status: RichDocumentStatus,
    pub initially_expanded: bool,
    pub metadata: Vec<(String, String)>,
}

impl RichExtensionBlock {
    pub fn new(renderer: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            renderer: renderer.into(),
            title: title.into(),
            summary: None,
            body: String::new(),
            status: RichDocumentStatus::Neutral,
            initially_expanded: false,
            metadata: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RichDocumentBlockKind {
    Paragraph {
        spans: Vec<RichDocumentSpan>,
    },
    Heading {
        level: u8,
        spans: Vec<RichDocumentSpan>,
    },
    BlockQuote {
        label: Option<String>,
        spans: Vec<RichDocumentSpan>,
    },
    List {
        start: Option<u64>,
        items: Vec<RichListItem>,
    },
    CodeBlock {
        language: Option<String>,
        code: String,
    },
    Table(RichTable),
    ThematicBreak,
    Attachment(RichAttachment),
    Extension(RichExtensionBlock),
}

impl RichDocumentBlockKind {
    pub fn renderer_key(&self) -> String {
        match self {
            Self::Paragraph { .. } => "paragraph".to_string(),
            Self::Heading { .. } => "heading".to_string(),
            Self::BlockQuote { .. } => "block-quote".to_string(),
            Self::List { .. } => "list".to_string(),
            Self::CodeBlock { .. } => "code-block".to_string(),
            Self::Table(_) => "table".to_string(),
            Self::ThematicBreak => "thematic-break".to_string(),
            Self::Attachment(_) => "attachment".to_string(),
            Self::Extension(extension) => format!("extension:{}", extension.renderer),
        }
    }

    pub fn plain_text(&self) -> String {
        match self {
            Self::Paragraph { spans }
            | Self::Heading { spans, .. }
            | Self::BlockQuote { spans, .. } => spans_plain_text(spans),
            Self::List { start, items } => {
                let mut next = start.unwrap_or(1);
                items
                    .iter()
                    .map(|item| {
                        let marker = if let Some(number) = item.number {
                            format!("{number}. ")
                        } else if start.is_some() && item.depth == 0 {
                            // A list built by hand numbers its items in order.
                            let marker = format!("{next}. ");
                            next = next.saturating_add(1);
                            marker
                        } else {
                            "- ".to_string()
                        };
                        format!("{}{marker}{}", "  ".repeat(item.depth), item.plain_text())
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            Self::CodeBlock { code, .. } => code.clone(),
            Self::Table(table) => table
                .all_rows()
                .map(|row| {
                    row.iter()
                        .map(RichTableCell::plain_text)
                        .collect::<Vec<_>>()
                        .join("\t")
                })
                .collect::<Vec<_>>()
                .join("\n"),
            Self::ThematicBreak => String::new(),
            Self::Attachment(attachment) => attachment.name.clone(),
            Self::Extension(extension) => {
                if extension.body.is_empty() {
                    extension.title.clone()
                } else {
                    format!("{}\n{}", extension.title, extension.body)
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichDocumentBlock {
    pub id: RichBlockId,
    pub source_range: Range<usize>,
    pub kind: RichDocumentBlockKind,
}

impl RichDocumentBlock {
    pub fn plain_text(&self) -> String {
        self.kind.plain_text()
    }

    pub fn renderer_key(&self) -> String {
        self.kind.renderer_key()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RichDocumentUpdate {
    pub revision: u64,
    pub reparsed_source: Range<usize>,
    pub reused_prefix_blocks: usize,
    pub changed_block_ids: Vec<RichBlockId>,
    pub append_only: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RichDocumentSnapshot {
    pub revision: u64,
    pub markdown: String,
    pub blocks: Vec<RichDocumentBlock>,
    pub last_update: RichDocumentUpdate,
}

#[derive(Clone)]
pub struct RichDocumentModel {
    inner: Arc<Mutex<RichDocumentModelInner>>,
    revision: Signal<u64>,
    structure_revision: Signal<u64>,
}

struct RichDocumentModelInner {
    markdown: String,
    segments: Vec<RichDocumentSegment>,
    block_signals: HashMap<RichBlockId, Signal<RichDocumentBlock>>,
    ids_by_origin: HashMap<(usize, &'static str), RichBlockId>,
    next_id: u64,
    revision: u64,
    last_update: RichDocumentUpdate,
}

enum RichDocumentSegment {
    Markdown {
        source_range: Range<usize>,
        blocks: Vec<RichDocumentBlock>,
        /// Number of blocks before the part that the next append can change.
        stable_prefix: usize,
    },
    Structured(RichDocumentBlock),
}

impl RichDocumentSegment {
    fn blocks(&self) -> &[RichDocumentBlock] {
        match self {
            Self::Markdown { blocks, .. } => blocks,
            Self::Structured(block) => std::slice::from_ref(block),
        }
    }
}

// Block source ranges can overlap (for example, a list containing a code
// block). Stop at the first overlap, even if a later block ends earlier.
fn stable_markdown_prefix(blocks: &[RichDocumentBlock]) -> usize {
    let Some(last) = blocks.last() else {
        return 0;
    };
    blocks
        .iter()
        .take_while(|block| block.source_range.end <= last.source_range.start)
        .count()
}

impl RichDocumentModel {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(RichDocumentModelInner {
                markdown: String::new(),
                segments: Vec::new(),
                block_signals: HashMap::new(),
                ids_by_origin: HashMap::new(),
                next_id: 1,
                revision: 0,
                last_update: RichDocumentUpdate::default(),
            })),
            revision: Signal::named("RichDocumentModel", 0),
            structure_revision: Signal::named("RichDocumentModel::structure", 0),
        }
    }

    pub fn from_markdown(markdown: impl Into<String>) -> Self {
        let model = Self::new();
        model.set_markdown(markdown);
        model
    }

    fn lock_inner(&self) -> MutexGuard<'_, RichDocumentModelInner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn revision(&self) -> u64 {
        self.lock_inner().revision
    }

    pub fn markdown(&self) -> String {
        self.lock_inner().markdown.clone()
    }

    pub fn blocks(&self) -> Vec<RichDocumentBlock> {
        flatten_blocks(&self.lock_inner())
    }

    pub fn snapshot(&self) -> RichDocumentSnapshot {
        let inner = self.lock_inner();
        RichDocumentSnapshot {
            revision: inner.revision,
            markdown: inner.markdown.clone(),
            blocks: flatten_blocks(&inner),
            last_update: inner.last_update.clone(),
        }
    }

    pub fn last_update(&self) -> RichDocumentUpdate {
        self.lock_inner().last_update.clone()
    }

    pub(crate) fn structure_observable(&self) -> &Signal<u64> {
        &self.structure_revision
    }

    pub fn set_markdown(&self, markdown: impl Into<String>) -> bool {
        let markdown = markdown.into();
        let (changed, structure_changed) = {
            let mut inner = self.lock_inner();
            if inner.markdown == markdown {
                return false;
            }
            let old = flatten_blocks(&inner);
            inner.markdown = markdown;
            let source_len = inner.markdown.len();
            let parsed = parse_markdown_blocks(&inner.markdown, 0);
            let markdown_blocks = assign_block_ids(&mut inner, parsed);
            let structured = inner
                .segments
                .drain(..)
                .filter_map(|segment| match segment {
                    RichDocumentSegment::Structured(mut block) => {
                        block.source_range = source_len..source_len;
                        Some(block)
                    }
                    RichDocumentSegment::Markdown { .. } => None,
                })
                .map(RichDocumentSegment::Structured)
                .collect::<Vec<_>>();
            inner.segments = Vec::with_capacity(structured.len() + 1);
            if source_len > 0 {
                inner.segments.push(RichDocumentSegment::Markdown {
                    source_range: 0..source_len,
                    stable_prefix: stable_markdown_prefix(&markdown_blocks),
                    blocks: markdown_blocks,
                });
            }
            inner.segments.extend(structured);
            let next = flatten_blocks(&inner);
            let structure_changed = commit_update(&mut inner, &old, &next, 0..source_len, 0, false);
            (inner.revision, structure_changed)
        };
        let _ = self.revision.set(changed);
        if structure_changed {
            let _ = self.structure_revision.set(changed);
        }
        true
    }

    /// Append a streaming Markdown fragment and reparse only the mutable tail.
    ///
    /// All blocks before the final Markdown block are retained byte-for-byte,
    /// including their stable IDs and any widget-local state keyed by them.
    pub fn append_markdown(&self, fragment: &str) -> bool {
        if fragment.is_empty() {
            return false;
        }
        let (changed, structure_changed) = {
            let mut inner = self.lock_inner();
            let old_source_len = inner.markdown.len();
            inner.markdown.push_str(fragment);
            let source_len = inner.markdown.len();
            // Keep the completed blocks in their original allocation.
            let (reparse_start, old) = match inner.segments.last_mut() {
                Some(RichDocumentSegment::Markdown {
                    source_range,
                    blocks,
                    stable_prefix,
                }) => {
                    let start = blocks
                        .last()
                        .map_or(source_range.start, |block| block.source_range.start)
                        .min(old_source_len);
                    source_range.end = source_len;
                    (start, blocks.split_off(*stable_prefix))
                }
                _ => (old_source_len, Vec::new()),
            };
            // There is exactly one signal for each live block before this edit.
            let reused_prefix_blocks = inner.block_signals.len() - old.len();
            let parsed = parse_markdown_blocks(&inner.markdown[reparse_start..], reparse_start);
            let next = assign_block_ids(&mut inner, parsed);
            let structure_changed = commit_update(
                &mut inner,
                &old,
                &next,
                reparse_start..source_len,
                reused_prefix_blocks,
                true,
            );
            if let Some(RichDocumentSegment::Markdown {
                blocks,
                stable_prefix,
                ..
            }) = inner.segments.last_mut()
            {
                // A nonempty replacement starts after the retained prefix. If
                // the tail vanished, the last retained block is mutable again.
                *stable_prefix = if next.is_empty() {
                    stable_markdown_prefix(blocks)
                } else {
                    blocks.len() + stable_markdown_prefix(&next)
                };
                blocks.extend(next);
            } else {
                inner.segments.push(RichDocumentSegment::Markdown {
                    source_range: reparse_start..source_len,
                    stable_prefix: stable_markdown_prefix(&next),
                    blocks: next,
                });
            }
            (inner.revision, structure_changed)
        };
        let _ = self.revision.set(changed);
        if structure_changed {
            let _ = self.structure_revision.set(changed);
        }
        true
    }

    pub fn append_attachment(&self, attachment: RichAttachment) -> RichBlockId {
        self.append_structured(RichDocumentBlockKind::Attachment(attachment))
    }

    pub fn append_extension(&self, extension: RichExtensionBlock) -> RichBlockId {
        self.append_structured(RichDocumentBlockKind::Extension(extension))
    }

    pub fn update_structured(&self, id: RichBlockId, kind: RichDocumentBlockKind) -> bool {
        if !matches!(
            kind,
            RichDocumentBlockKind::Attachment(_) | RichDocumentBlockKind::Extension(_)
        ) {
            return false;
        }
        let (changed, structure_changed) = {
            let mut inner = self.lock_inner();
            let Some(segment_index) = inner.segments.iter().position(
                |segment| matches!(segment, RichDocumentSegment::Structured(block) if block.id == id),
            )
            else {
                return false;
            };
            let reused_prefix_blocks = inner.segments[..segment_index]
                .iter()
                .map(|segment| segment.blocks().len())
                .sum();
            let RichDocumentSegment::Structured(block) = &mut inner.segments[segment_index] else {
                unreachable!("structured segment index changed")
            };
            if block.kind == kind {
                return false;
            }
            let old = block.clone();
            block.kind = kind;
            let next = block.clone();
            let end = inner.markdown.len();
            let structure_changed = commit_update(
                &mut inner,
                &[old],
                &[next],
                end..end,
                reused_prefix_blocks,
                false,
            );
            (inner.revision, structure_changed)
        };
        let _ = self.revision.set(changed);
        if structure_changed {
            let _ = self.structure_revision.set(changed);
        }
        true
    }

    fn append_structured(&self, kind: RichDocumentBlockKind) -> RichBlockId {
        let (id, revision, structure_changed) = {
            let mut inner = self.lock_inner();
            let id = RichBlockId::new(inner.next_id);
            inner.next_id = inner.next_id.wrapping_add(1).max(1);
            let end = inner.markdown.len();
            let block = RichDocumentBlock {
                id,
                source_range: end..end,
                kind,
            };
            let reused_prefix_blocks = inner.block_signals.len();
            let structure_changed = commit_update(
                &mut inner,
                &[],
                std::slice::from_ref(&block),
                end..end,
                reused_prefix_blocks,
                true,
            );
            inner.segments.push(RichDocumentSegment::Structured(block));
            (id, inner.revision, structure_changed)
        };
        let _ = self.revision.set(revision);
        if structure_changed {
            let _ = self.structure_revision.set(revision);
        }
        id
    }
}

impl Default for RichDocumentModel {
    fn default() -> Self {
        Self::new()
    }
}

impl Observable<u64> for RichDocumentModel {
    fn source_id(&self) -> SourceId {
        self.revision.source_id()
    }

    fn source_name(&self) -> Arc<str> {
        self.revision.source_name()
    }

    fn get(&self) -> u64 {
        self.revision.get()
    }

    fn subscribe(&self, observer: Observer) -> Subscription {
        self.revision.subscribe(observer)
    }
}

fn flatten_blocks(inner: &RichDocumentModelInner) -> Vec<RichDocumentBlock> {
    inner
        .segments
        .iter()
        .flat_map(RichDocumentSegment::blocks)
        .cloned()
        .collect()
}

fn assign_block_ids(
    inner: &mut RichDocumentModelInner,
    parsed: Vec<ParsedBlock>,
) -> Vec<RichDocumentBlock> {
    parsed
        .into_iter()
        .map(|parsed| {
            let origin = (parsed.source_range.start, block_discriminant(&parsed.kind));
            let id = *inner.ids_by_origin.entry(origin).or_insert_with(|| {
                let id = RichBlockId::new(inner.next_id);
                inner.next_id = inner.next_id.wrapping_add(1).max(1);
                id
            });
            RichDocumentBlock {
                id,
                source_range: parsed.source_range,
                kind: parsed.kind,
            }
        })
        .collect()
}

// Both slices cover only the replaced range. No ID outside that range
// changes ownership, so its signal and subscriptions must stay untouched.
fn commit_update(
    inner: &mut RichDocumentModelInner,
    old: &[RichDocumentBlock],
    next: &[RichDocumentBlock],
    reparsed_source: Range<usize>,
    reused_prefix_blocks: usize,
    append_only: bool,
) -> bool {
    inner.revision = inner.revision.wrapping_add(1);
    let mut removed = old
        .iter()
        .map(|block| (block.id, block))
        .collect::<HashMap<_, _>>();
    let mut changed_block_ids = Vec::new();
    for block in next {
        if removed.remove(&block.id) != Some(block) {
            changed_block_ids.push(block.id);
        }
    }
    for block in old {
        if removed.contains_key(&block.id) {
            changed_block_ids.push(block.id);
            inner.block_signals.remove(&block.id);
        }
    }
    inner.last_update = RichDocumentUpdate {
        revision: inner.revision,
        reparsed_source,
        reused_prefix_blocks,
        changed_block_ids,
        append_only,
    };
    reconcile_block_signals(inner, old, next)
}

fn reconcile_block_signals(
    inner: &mut RichDocumentModelInner,
    old: &[RichDocumentBlock],
    next: &[RichDocumentBlock],
) -> bool {
    let structure_changed = old.len() != next.len()
        || old
            .iter()
            .zip(next)
            .any(|(a, b)| a.id != b.id || a.renderer_key() != b.renderer_key());
    for block in next {
        if let Some(signal) = inner.block_signals.get(&block.id) {
            let _ = signal.set(block.clone());
        } else {
            inner.block_signals.insert(
                block.id,
                Signal::named(format!("RichDocumentBlock({})", block.id), block.clone()),
            );
        }
    }
    structure_changed
}

fn block_discriminant(kind: &RichDocumentBlockKind) -> &'static str {
    match kind {
        RichDocumentBlockKind::Paragraph { .. } => "paragraph",
        RichDocumentBlockKind::Heading { .. } => "heading",
        RichDocumentBlockKind::BlockQuote { .. } => "quote",
        RichDocumentBlockKind::List { .. } => "list",
        RichDocumentBlockKind::CodeBlock { .. } => "code",
        RichDocumentBlockKind::Table(_) => "table",
        RichDocumentBlockKind::ThematicBreak => "rule",
        RichDocumentBlockKind::Attachment(_) => "attachment",
        RichDocumentBlockKind::Extension(_) => "extension",
    }
}

struct ParsedBlock {
    source_range: Range<usize>,
    kind: RichDocumentBlockKind,
}

#[derive(Clone, Default)]
struct InlineContext {
    strong: usize,
    emphasis: usize,
    strikethrough: usize,
    code: usize,
    link: Option<RichLink>,
    image: Option<RichInlineImage>,
}

enum ParseBlock {
    Text {
        start: usize,
        end: usize,
        kind: TextBlockKind,
        spans: Vec<RichDocumentSpan>,
    },
    Code {
        start: usize,
        end: usize,
        language: Option<String>,
        code: String,
    },
    List {
        start: usize,
        end: usize,
        ordered_start: Option<u64>,
        items: Vec<RichListItem>,
        current_item: Option<RichListItem>,
    },
    Table {
        start: usize,
        end: usize,
        alignments: Vec<RichTableAlignment>,
        header: Vec<RichTableCell>,
        rows: Vec<Vec<RichTableCell>>,
        in_header: bool,
        current_row: Vec<RichTableCell>,
        current_cell: Option<Vec<RichDocumentSpan>>,
    },
}

#[derive(Clone)]
enum TextBlockKind {
    Paragraph,
    Heading(u8),
    Quote(Option<String>),
}

fn parse_markdown_blocks(markdown: &str, base: usize) -> Vec<ParsedBlock> {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_GFM);
    let mut blocks = Vec::new();
    let mut current: Option<ParseBlock> = None;
    let mut inline = InlineContext::default();
    let mut quote_label: Option<String> = None;
    // The lists open around the current item, outermost first. Each holds
    // the number its next item takes, or `None` for a bulleted list.
    let mut list_stack: Vec<Option<u64>> = Vec::new();

    for (event, local_range) in Parser::new_ext(markdown, options).into_offset_iter() {
        let range = base + local_range.start..base + local_range.end;
        match event {
            MarkdownEvent::Start(Tag::Paragraph) => {
                if current.is_none() {
                    current = Some(ParseBlock::Text {
                        start: range.start,
                        end: range.end,
                        kind: TextBlockKind::Paragraph,
                        spans: Vec::new(),
                    });
                }
            }
            MarkdownEvent::End(TagEnd::Paragraph) => {
                extend_end(&mut current, range.end);
                if !matches!(current, Some(ParseBlock::List { .. })) {
                    finish_block(&mut current, &mut blocks);
                }
            }
            MarkdownEvent::Start(Tag::Heading { level, .. }) => {
                finish_block(&mut current, &mut blocks);
                current = Some(ParseBlock::Text {
                    start: range.start,
                    end: range.end,
                    kind: TextBlockKind::Heading(heading_level(level)),
                    spans: Vec::new(),
                });
            }
            MarkdownEvent::End(TagEnd::Heading(_)) => {
                extend_end(&mut current, range.end);
                finish_block(&mut current, &mut blocks);
            }
            MarkdownEvent::Start(Tag::BlockQuote(kind)) => {
                finish_block(&mut current, &mut blocks);
                quote_label = kind.map(|kind| format!("{kind:?}"));
                current = Some(ParseBlock::Text {
                    start: range.start,
                    end: range.end,
                    kind: TextBlockKind::Quote(quote_label.clone()),
                    spans: Vec::new(),
                });
            }
            MarkdownEvent::End(TagEnd::BlockQuote(_)) => {
                extend_end(&mut current, range.end);
                finish_block(&mut current, &mut blocks);
                quote_label = None;
            }
            MarkdownEvent::Start(Tag::CodeBlock(kind)) => {
                finish_block(&mut current, &mut blocks);
                current = Some(ParseBlock::Code {
                    start: range.start,
                    end: range.end,
                    language: match kind {
                        CodeBlockKind::Indented => None,
                        CodeBlockKind::Fenced(language) => {
                            let language = language.trim();
                            (!language.is_empty()).then(|| language.to_string())
                        }
                    },
                    code: String::new(),
                });
            }
            MarkdownEvent::End(TagEnd::CodeBlock) => {
                extend_end(&mut current, range.end);
                finish_block(&mut current, &mut blocks);
            }
            MarkdownEvent::Start(Tag::List(start)) => {
                if matches!(current, Some(ParseBlock::List { .. })) {
                    // A list inside an item: its items join this block, one
                    // level deeper, after the item they belong to.
                    finish_list_item(&mut current, range.start);
                } else {
                    finish_block(&mut current, &mut blocks);
                    current = Some(ParseBlock::List {
                        start: range.start,
                        end: range.end,
                        ordered_start: start,
                        items: Vec::new(),
                        current_item: None,
                    });
                }
                list_stack.push(start);
            }
            MarkdownEvent::End(TagEnd::List(_)) => {
                finish_list_item(&mut current, range.end);
                extend_end(&mut current, range.end);
                list_stack.pop();
                if list_stack.is_empty() {
                    finish_block(&mut current, &mut blocks);
                }
            }
            MarkdownEvent::Start(Tag::Item) => {
                finish_list_item(&mut current, range.start);
                if !matches!(current, Some(ParseBlock::List { .. })) && !list_stack.is_empty() {
                    // Another block, such as code, came between the items.
                    // The list picks up after it, at the number it reached.
                    finish_block(&mut current, &mut blocks);
                    current = Some(ParseBlock::List {
                        start: range.start,
                        end: range.end,
                        ordered_start: list_stack.last().copied().flatten(),
                        items: Vec::new(),
                        current_item: None,
                    });
                }
                if let Some(ParseBlock::List { current_item, .. }) = &mut current {
                    let depth = list_stack.len().saturating_sub(1);
                    let number = list_stack.last_mut().and_then(|next| {
                        let number = *next;
                        if let Some(next) = next {
                            *next = next.saturating_add(1);
                        }
                        number
                    });
                    *current_item = Some(RichListItem {
                        source_range: range.clone(),
                        spans: Vec::new(),
                        checked: None,
                        depth,
                        number,
                    });
                }
            }
            MarkdownEvent::End(TagEnd::Item) => finish_list_item(&mut current, range.end),
            MarkdownEvent::Start(Tag::Emphasis) => inline.emphasis += 1,
            MarkdownEvent::End(TagEnd::Emphasis) => {
                inline.emphasis = inline.emphasis.saturating_sub(1);
            }
            MarkdownEvent::Start(Tag::Strong) => inline.strong += 1,
            MarkdownEvent::End(TagEnd::Strong) => {
                inline.strong = inline.strong.saturating_sub(1);
            }
            MarkdownEvent::Start(Tag::Strikethrough) => inline.strikethrough += 1,
            MarkdownEvent::End(TagEnd::Strikethrough) => {
                inline.strikethrough = inline.strikethrough.saturating_sub(1);
            }
            MarkdownEvent::Start(Tag::Link {
                dest_url, title, ..
            }) => {
                inline.link = Some(RichLink {
                    destination: dest_url.to_string(),
                    title: (!title.is_empty()).then(|| title.to_string()),
                });
            }
            MarkdownEvent::End(TagEnd::Link) => inline.link = None,
            MarkdownEvent::Start(Tag::Image {
                dest_url, title, ..
            }) => {
                inline.image = Some(RichInlineImage {
                    source: dest_url.to_string(),
                    alt: String::new(),
                    title: (!title.is_empty()).then(|| title.to_string()),
                });
            }
            MarkdownEvent::End(TagEnd::Image) => {
                if let Some(image) = inline.image.take() {
                    let display = if image.alt.is_empty() {
                        "Image".to_string()
                    } else {
                        image.alt.clone()
                    };
                    push_span(&mut current, display, range, &inline, Some(image));
                }
            }
            MarkdownEvent::Text(text) => {
                if let Some(image) = &mut inline.image {
                    image.alt.push_str(&text);
                } else if let Some(ParseBlock::Code { code, end, .. }) = &mut current {
                    code.push_str(&text);
                    *end = (*end).max(range.end);
                } else {
                    ensure_text_block(&mut current, range.start, quote_label.clone());
                    push_span(&mut current, text.to_string(), range, &inline, None);
                }
            }
            MarkdownEvent::Code(code) => {
                ensure_text_block(&mut current, range.start, quote_label.clone());
                inline.code += 1;
                push_span(&mut current, code.to_string(), range, &inline, None);
                inline.code = inline.code.saturating_sub(1);
            }
            MarkdownEvent::SoftBreak | MarkdownEvent::HardBreak => {
                ensure_text_block(&mut current, range.start, quote_label.clone());
                push_span(&mut current, "\n".to_string(), range, &inline, None);
            }
            MarkdownEvent::TaskListMarker(checked) => {
                if let Some(ParseBlock::List {
                    current_item: Some(item),
                    ..
                }) = &mut current
                {
                    item.checked = Some(checked);
                    // A task shows its checkbox, so it hands its number back.
                    if item.number.take().is_some()
                        && let Some(Some(next)) = list_stack.last_mut()
                    {
                        *next = next.saturating_sub(1);
                    }
                }
            }
            MarkdownEvent::Start(Tag::Table(alignments)) => {
                finish_block(&mut current, &mut blocks);
                current = Some(ParseBlock::Table {
                    start: range.start,
                    end: range.end,
                    alignments: alignments
                        .into_iter()
                        .map(|alignment| match alignment {
                            pulldown_cmark::Alignment::Center => RichTableAlignment::Center,
                            pulldown_cmark::Alignment::Right => RichTableAlignment::End,
                            pulldown_cmark::Alignment::None | pulldown_cmark::Alignment::Left => {
                                RichTableAlignment::Start
                            }
                        })
                        .collect(),
                    header: Vec::new(),
                    rows: Vec::new(),
                    in_header: false,
                    current_row: Vec::new(),
                    current_cell: None,
                });
            }
            MarkdownEvent::End(TagEnd::Table) => {
                extend_end(&mut current, range.end);
                finish_block(&mut current, &mut blocks);
            }
            MarkdownEvent::Start(Tag::TableHead) => {
                if let Some(ParseBlock::Table { in_header, .. }) = &mut current {
                    *in_header = true;
                }
            }
            MarkdownEvent::End(TagEnd::TableHead) => {
                if let Some(ParseBlock::Table {
                    in_header,
                    header,
                    current_row,
                    ..
                }) = &mut current
                {
                    *in_header = false;
                    *header = std::mem::take(current_row);
                }
            }
            MarkdownEvent::Start(Tag::TableRow) => {
                if let Some(ParseBlock::Table { current_row, .. }) = &mut current {
                    current_row.clear();
                }
            }
            MarkdownEvent::End(TagEnd::TableRow) => {
                if let Some(ParseBlock::Table {
                    rows, current_row, ..
                }) = &mut current
                {
                    rows.push(std::mem::take(current_row));
                }
            }
            MarkdownEvent::Start(Tag::TableCell) => {
                if let Some(ParseBlock::Table { current_cell, .. }) = &mut current {
                    *current_cell = Some(Vec::new());
                }
            }
            MarkdownEvent::End(TagEnd::TableCell) => {
                if let Some(ParseBlock::Table {
                    current_row,
                    current_cell,
                    ..
                }) = &mut current
                {
                    current_row.push(RichTableCell {
                        spans: current_cell.take().unwrap_or_default(),
                    });
                }
            }
            MarkdownEvent::Rule => {
                finish_block(&mut current, &mut blocks);
                blocks.push(ParsedBlock {
                    source_range: range,
                    kind: RichDocumentBlockKind::ThematicBreak,
                });
            }
            MarkdownEvent::Html(html) | MarkdownEvent::InlineHtml(html) => {
                ensure_text_block(&mut current, range.start, quote_label.clone());
                push_span(&mut current, html.to_string(), range, &inline, None);
            }
            MarkdownEvent::FootnoteReference(reference) => {
                ensure_text_block(&mut current, range.start, quote_label.clone());
                push_span(&mut current, format!("[{reference}]"), range, &inline, None);
            }
            _ => {}
        }
    }
    finish_block(&mut current, &mut blocks);
    blocks
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn ensure_text_block(current: &mut Option<ParseBlock>, start: usize, quote: Option<String>) {
    if current.is_none() {
        *current = Some(ParseBlock::Text {
            start,
            end: start,
            kind: quote.map_or(TextBlockKind::Paragraph, |label| {
                TextBlockKind::Quote(Some(label))
            }),
            spans: Vec::new(),
        });
    }
}

fn push_span(
    current: &mut Option<ParseBlock>,
    text: String,
    source_range: Range<usize>,
    inline: &InlineContext,
    image: Option<RichInlineImage>,
) {
    let style = RichInlineStyle {
        strong: inline.strong > 0,
        emphasis: inline.emphasis > 0,
        strikethrough: inline.strikethrough > 0,
    };
    let kind = if let Some(image) = image {
        RichInlineKind::Image(image)
    } else if inline.code > 0 {
        RichInlineKind::Code
    } else if let Some(link) = &inline.link {
        RichInlineKind::Link(link.clone())
    } else {
        RichInlineKind::Text
    };
    let span = RichDocumentSpan {
        text,
        source_range: source_range.clone(),
        style,
        kind,
    };
    match current {
        Some(ParseBlock::Text { spans, end, .. }) => {
            spans.push(span);
            *end = (*end).max(source_range.end);
        }
        Some(ParseBlock::List {
            current_item, end, ..
        }) => {
            if current_item.is_none() {
                *current_item = Some(RichListItem {
                    source_range: source_range.clone(),
                    spans: Vec::new(),
                    checked: None,
                    depth: 0,
                    number: None,
                });
            }
            if let Some(item) = current_item {
                item.source_range.end = item.source_range.end.max(source_range.end);
                item.spans.push(span);
            }
            *end = (*end).max(source_range.end);
        }
        Some(ParseBlock::Table {
            current_cell, end, ..
        }) => {
            if let Some(cell) = current_cell {
                cell.push(span);
            }
            *end = (*end).max(source_range.end);
        }
        Some(ParseBlock::Code { .. }) | None => {}
    }
}

fn finish_list_item(current: &mut Option<ParseBlock>, end: usize) {
    if let Some(ParseBlock::List {
        items,
        current_item,
        ..
    }) = current
        && let Some(mut item) = current_item.take()
    {
        item.source_range.end = item.source_range.end.max(end);
        items.push(item);
    }
}

fn extend_end(current: &mut Option<ParseBlock>, end: usize) {
    match current {
        Some(ParseBlock::Text { end: current, .. })
        | Some(ParseBlock::Code { end: current, .. })
        | Some(ParseBlock::List { end: current, .. })
        | Some(ParseBlock::Table { end: current, .. }) => *current = (*current).max(end),
        None => {}
    }
}

fn finish_block(current: &mut Option<ParseBlock>, blocks: &mut Vec<ParsedBlock>) {
    let Some(block) = current.take() else {
        return;
    };
    let parsed = match block {
        ParseBlock::Text {
            start,
            end,
            kind,
            spans,
        } => {
            if spans.is_empty() {
                return;
            }
            let kind = match kind {
                TextBlockKind::Paragraph => RichDocumentBlockKind::Paragraph { spans },
                TextBlockKind::Heading(level) => RichDocumentBlockKind::Heading { level, spans },
                TextBlockKind::Quote(label) => RichDocumentBlockKind::BlockQuote { label, spans },
            };
            ParsedBlock {
                source_range: start..end.max(start),
                kind,
            }
        }
        ParseBlock::Code {
            start,
            end,
            language,
            code,
        } => ParsedBlock {
            source_range: start..end.max(start),
            kind: RichDocumentBlockKind::CodeBlock { language, code },
        },
        ParseBlock::List {
            start,
            end,
            ordered_start,
            mut items,
            current_item,
        } => {
            if let Some(item) = current_item {
                items.push(item);
            }
            if items.is_empty() {
                return;
            }
            ParsedBlock {
                source_range: start..end.max(start),
                kind: RichDocumentBlockKind::List {
                    start: ordered_start,
                    items,
                },
            }
        }
        ParseBlock::Table {
            start,
            end,
            alignments,
            header,
            rows,
            ..
        } => ParsedBlock {
            source_range: start..end.max(start),
            kind: RichDocumentBlockKind::Table(RichTable {
                alignments,
                header,
                rows,
            }),
        },
    };
    blocks.push(parsed);
}

fn spans_plain_text(spans: &[RichDocumentSpan]) -> String {
    spans.iter().map(|span| span.text.as_str()).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RichSyntaxTokenKind {
    Keyword,
    String,
    Number,
    Comment,
    Type,
    Function,
    Property,
    Added,
    Removed,
    Header,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichSyntaxSpan {
    pub range: Range<usize>,
    pub kind: RichSyntaxTokenKind,
}

pub trait RichSyntaxHighlighter {
    fn highlight(&self, language: Option<&str>, source: &str) -> Vec<RichSyntaxSpan>;

    /// A number that changes whenever the same code can be highlighted
    /// differently than before, for example after a grammar finished
    /// loading.
    ///
    /// A code block keeps its text layout, and does not call
    /// [`highlight`](Self::highlight) again, while its code, this number and
    /// the rest of what it was laid out from are unchanged. The number is
    /// read each time the view or one of its code blocks is measured, so
    /// return a stored value. Changing it does not by itself ask for a
    /// layout: request a measure of the view, or of the window, when it
    /// changes. The view then measures its blocks again, and every code
    /// block that was highlighted under another revision lays out again.
    ///
    /// The default is `0`: a highlighter that always answers the same for
    /// the same code needs no revision.
    fn revision(&self) -> u64 {
        0
    }
}

impl<F> RichSyntaxHighlighter for F
where
    F: Fn(Option<&str>, &str) -> Vec<RichSyntaxSpan>,
{
    fn highlight(&self, language: Option<&str>, source: &str) -> Vec<RichSyntaxSpan> {
        self(language, source)
    }
}

/// Lightweight dependency-free lexer used by the default code-block renderer.
///
/// It deliberately recognizes broad token classes rather than implementing a
/// language grammar. Applications can replace it with tree-sitter, syntect, or
/// an LSP-backed highlighter through [`RichSyntaxHighlighter`].
#[derive(Clone, Copy, Debug, Default)]
pub struct BasicSyntaxHighlighter;

impl RichSyntaxHighlighter for BasicSyntaxHighlighter {
    fn highlight(&self, language: Option<&str>, source: &str) -> Vec<RichSyntaxSpan> {
        let language = language.unwrap_or_default().to_ascii_lowercase();
        if matches!(language.as_str(), "diff" | "patch") {
            return highlight_diff(source);
        }
        highlight_code(&language, source)
    }
}

fn highlight_diff(source: &str) -> Vec<RichSyntaxSpan> {
    let mut spans = Vec::new();
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let kind = if line.starts_with("@@") || line.starts_with("diff ") {
            Some(RichSyntaxTokenKind::Header)
        } else if line.starts_with('+') && !line.starts_with("+++") {
            Some(RichSyntaxTokenKind::Added)
        } else if line.starts_with('-') && !line.starts_with("---") {
            Some(RichSyntaxTokenKind::Removed)
        } else {
            None
        };
        if let Some(kind) = kind {
            spans.push(RichSyntaxSpan {
                range: offset..offset + line.len(),
                kind,
            });
        }
        offset += line.len();
    }
    spans
}

fn highlight_code(language: &str, source: &str) -> Vec<RichSyntaxSpan> {
    let mut spans = Vec::new();
    let bytes = source.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if starts_line_comment(language, bytes, index) {
            let end = source[index..]
                .find('\n')
                .map_or(source.len(), |relative| index + relative);
            spans.push(RichSyntaxSpan {
                range: index..end,
                kind: RichSyntaxTokenKind::Comment,
            });
            index = end;
            continue;
        }
        if matches!(bytes[index], b'\'' | b'"' | b'`') {
            let quote = bytes[index];
            let start = index;
            index += 1;
            while index < bytes.len() {
                if bytes[index] == b'\\' {
                    index = (index + 2).min(bytes.len());
                } else if bytes[index] == quote {
                    index += 1;
                    break;
                } else {
                    index += 1;
                }
            }
            spans.push(RichSyntaxSpan {
                range: start..index,
                kind: RichSyntaxTokenKind::String,
            });
            continue;
        }
        if bytes[index].is_ascii_digit() {
            let start = index;
            index += 1;
            while index < bytes.len()
                && (bytes[index].is_ascii_alphanumeric()
                    || matches!(bytes[index], b'.' | b'_' | b'x' | b'o' | b'b'))
            {
                index += 1;
            }
            spans.push(RichSyntaxSpan {
                range: start..index,
                kind: RichSyntaxTokenKind::Number,
            });
            continue;
        }
        if bytes[index].is_ascii_alphabetic() || bytes[index] == b'_' {
            let start = index;
            index += 1;
            while index < bytes.len()
                && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_')
            {
                index += 1;
            }
            let word = &source[start..index];
            if is_keyword(language, word) {
                spans.push(RichSyntaxSpan {
                    range: start..index,
                    kind: RichSyntaxTokenKind::Keyword,
                });
            } else if word.chars().next().is_some_and(char::is_uppercase) {
                spans.push(RichSyntaxSpan {
                    range: start..index,
                    kind: RichSyntaxTokenKind::Type,
                });
            }
            continue;
        }
        index += source[index..].chars().next().map_or(1, char::len_utf8);
    }
    spans
}

fn starts_line_comment(language: &str, bytes: &[u8], index: usize) -> bool {
    if bytes.get(index..index + 2) == Some(b"//") {
        return true;
    }
    bytes[index] == b'#'
        && matches!(
            language,
            "python" | "py" | "shell" | "sh" | "bash" | "zsh" | "toml" | "yaml" | "yml"
        )
}

fn is_keyword(language: &str, word: &str) -> bool {
    const COMMON: &[&str] = &[
        "as",
        "async",
        "await",
        "break",
        "case",
        "class",
        "const",
        "continue",
        "default",
        "do",
        "else",
        "enum",
        "export",
        "extends",
        "false",
        "fn",
        "for",
        "from",
        "function",
        "if",
        "impl",
        "import",
        "in",
        "interface",
        "let",
        "loop",
        "match",
        "mod",
        "move",
        "mut",
        "new",
        "none",
        "null",
        "pub",
        "return",
        "self",
        "static",
        "struct",
        "super",
        "switch",
        "trait",
        "true",
        "try",
        "type",
        "use",
        "var",
        "where",
        "while",
        "yield",
    ];
    COMMON.contains(&word)
        || (matches!(language, "python" | "py")
            && matches!(
                word,
                "def" | "elif" | "except" | "finally" | "lambda" | "with"
            ))
}

#[cfg(test)]
mod model_tests {
    use super::*;

    #[test]
    fn markdown_parser_preserves_structure_and_inline_actions() {
        let model = RichDocumentModel::from_markdown(
            "# Report\n\nRead [docs](https://example.test) and `code`.\n\n- one\n- [x] two\n\n```rust\nlet n = 42;\n```",
        );
        let blocks = model.blocks();
        assert!(matches!(
            blocks[0].kind,
            RichDocumentBlockKind::Heading { level: 1, .. }
        ));
        assert!(matches!(
            blocks[1].kind,
            RichDocumentBlockKind::Paragraph { ref spans }
                if spans.iter().any(|span| matches!(span.kind, RichInlineKind::Link(_)))
                    && spans.iter().any(|span| matches!(span.kind, RichInlineKind::Code))
        ));
        assert!(matches!(
            blocks[2].kind,
            RichDocumentBlockKind::List { ref items, .. }
                if items.len() == 2 && items[1].checked == Some(true)
        ));
        assert!(matches!(
            blocks[3].kind,
            RichDocumentBlockKind::CodeBlock { ref language, ref code }
                if language.as_deref() == Some("rust") && code.contains("let n")
        ));
    }

    fn list_shape(kind: &RichDocumentBlockKind) -> Vec<(String, usize, Option<u64>)> {
        let RichDocumentBlockKind::List { items, .. } = kind else {
            panic!("expected a list, found {kind:?}");
        };
        items
            .iter()
            .map(|item| (item.plain_text(), item.depth, item.number))
            .collect()
    }

    #[test]
    fn nested_lists_keep_their_levels_numbers_and_the_items_after_them() {
        let model = RichDocumentModel::from_markdown(
            "1. one\n   - inner a\n   - inner b\n2. two\n   1. deep\n3. three",
        );
        let blocks = model.blocks();
        assert_eq!(
            blocks.len(),
            1,
            "the nested lists stay in their list's block"
        );
        assert_eq!(
            list_shape(&blocks[0].kind),
            [
                ("one".to_string(), 0, Some(1)),
                ("inner a".to_string(), 1, None),
                ("inner b".to_string(), 1, None),
                ("two".to_string(), 0, Some(2)),
                ("deep".to_string(), 1, Some(1)),
                ("three".to_string(), 0, Some(3)),
            ]
        );
        assert_eq!(
            blocks[0].kind.plain_text(),
            "1. one\n  - inner a\n  - inner b\n2. two\n  1. deep\n3. three"
        );
    }

    #[test]
    fn a_list_picks_up_its_numbering_after_a_code_block_in_an_item() {
        let model = RichDocumentModel::from_markdown(
            "1. Install:\n\n   ```bash\n   cargo install tool\n   ```\n\n2. Run it",
        );
        let blocks = model.blocks();
        assert_eq!(blocks.len(), 3, "list, code, list: {blocks:?}");
        assert_eq!(
            list_shape(&blocks[0].kind),
            [("Install:".to_string(), 0, Some(1))]
        );
        assert!(matches!(
            blocks[1].kind,
            RichDocumentBlockKind::CodeBlock { ref code, .. } if code.contains("cargo install")
        ));
        assert_eq!(
            list_shape(&blocks[2].kind),
            [("Run it".to_string(), 0, Some(2))],
            "the item after the code is still an item, with its number"
        );
    }

    #[test]
    fn tables_keep_their_cells_and_alignments() {
        let model = RichDocumentModel::from_markdown(
            "| Name | Qty |\n|:-----|----:|\n| Bolt | 12 |\n| **Nut** | 7 |\n\nafter",
        );
        let blocks = model.blocks();
        let RichDocumentBlockKind::Table(table) = &blocks[0].kind else {
            panic!("expected a table, found {:?}", blocks[0].kind);
        };
        assert_eq!(
            table.alignments,
            [RichTableAlignment::Start, RichTableAlignment::End]
        );
        let texts = |row: &[RichTableCell]| {
            row.iter()
                .map(RichTableCell::plain_text)
                .collect::<Vec<_>>()
        };
        assert_eq!(texts(&table.header), ["Name", "Qty"]);
        assert_eq!(table.rows.len(), 2);
        assert_eq!(texts(&table.rows[0]), ["Bolt", "12"]);
        assert_eq!(texts(&table.rows[1]), ["Nut", "7"]);
        assert!(
            table.rows[1][0].spans[0].style.strong,
            "cells keep their inline styles"
        );
        assert_eq!(blocks[0].kind.plain_text(), "Name\tQty\nBolt\t12\nNut\t7");
        assert!(
            matches!(blocks[1].kind, RichDocumentBlockKind::Paragraph { .. }),
            "text after the table is its own block"
        );
    }

    #[test]
    fn streaming_append_reparses_only_tail_and_preserves_prefix_ids() {
        let model = RichDocumentModel::from_markdown("# Stable\n\nStreaming");
        let before = model.blocks();
        model.append_markdown(" text\n\n- next");
        let after = model.blocks();
        assert_eq!(before[0].id, after[0].id);
        assert_eq!(before[1].id, after[1].id);
        assert_eq!(after[1].plain_text(), "Streaming text");
        let update = model.last_update();
        assert!(update.append_only);
        assert_eq!(update.reused_prefix_blocks, 1);
        assert_eq!(update.reparsed_source.start, before[1].source_range.start);
    }

    #[test]
    fn append_reconciles_retyped_and_removed_tail_blocks_in_document_order() {
        let model = RichDocumentModel::from_markdown("Keep\n\nTitle");
        let old = model.blocks();
        let prefix = model.lock_inner().block_signals[&old[0].id].clone();
        model.append_markdown("\n---\n\nBody");
        let blocks = model.blocks();
        assert_eq!(blocks[0], old[0]);
        assert!(matches!(
            blocks[1].kind,
            RichDocumentBlockKind::Heading { level: 2, .. }
        ));
        let update = model.last_update();
        assert_eq!(update.reused_prefix_blocks, 1);
        assert_eq!(
            update.changed_block_ids,
            [blocks[1].id, blocks[2].id, old[1].id]
        );
        let inner = model.lock_inner();
        assert_eq!(
            prefix.source_id(),
            inner.block_signals[&old[0].id].source_id()
        );
        assert!(!inner.block_signals.contains_key(&old[1].id));
        assert_eq!(inner.block_signals.len(), blocks.len());
        for block in blocks {
            assert_eq!(inner.block_signals[&block.id].get(), block);
        }
    }

    #[test]
    fn streaming_signals_and_update_diagnostics_match_a_full_diff() {
        let model = RichDocumentModel::new();
        for fragment in [
            "\n",
            "Intro",
            " text",
            "\n\n",
            "# Heading",
            "\n\n- First",
            "\n- Second",
            "\n\n~~~rust\n",
            "let x = 1;",
            "\n~~~\n\n",
            "End",
            "\n\n1. first\n\n   ~~~\n   code\n   ~~~\n\n2. last",
            " item",
        ] {
            let before = model.snapshot();
            model.append_markdown(fragment);
            let after = model.snapshot();
            let update = after.last_update;
            assert_eq!(after.revision, before.revision + 1);
            assert_eq!(update.revision, after.revision);
            assert!(update.append_only);
            let prefix = update.reused_prefix_blocks;
            let start = before.blocks.last().map_or(0, |b| b.source_range.start);
            assert_eq!(update.reparsed_source, start..after.markdown.len());
            assert_eq!(
                prefix,
                before
                    .blocks
                    .iter()
                    .take_while(|b| b.source_range.end <= start)
                    .count()
            );
            assert_eq!(before.blocks[..prefix], after.blocks[..prefix]);
            let added_or_changed = after.blocks.iter().filter(|b| !before.blocks.contains(b));
            let removed = before
                .blocks
                .iter()
                .filter(|b| !after.blocks.iter().any(|n| n.id == b.id));
            let expected: Vec<_> = added_or_changed.chain(removed).map(|b| b.id).collect();
            assert_eq!(update.changed_block_ids, expected);
            let inner = model.lock_inner();
            assert_eq!(inner.block_signals.len(), after.blocks.len());
            for block in after.blocks {
                assert_eq!(inner.block_signals[&block.id].get(), block);
            }
        }
    }

    #[test]
    fn structured_blocks_update_in_place() {
        let model = RichDocumentModel::new();
        let id = model.append_extension(RichExtensionBlock::new("tool-call", "Search"));
        let mut changed = RichExtensionBlock::new("tool-call", "Search");
        changed.status = RichDocumentStatus::Success;
        changed.body = "3 results".to_string();
        assert!(model.update_structured(id, RichDocumentBlockKind::Extension(changed)));
        assert_eq!(model.blocks()[0].id, id);
        assert_eq!(model.last_update().changed_block_ids, vec![id]);
    }

    #[test]
    fn markdown_segments_remain_ordered_around_structured_blocks() {
        let model = RichDocumentModel::from_markdown("Before");
        let before_id = model.blocks()[0].id;
        let extension_id =
            model.append_extension(RichExtensionBlock::new("tool-call", "Operation"));

        model.append_markdown("\n\nAfter");
        let first = model.blocks();
        assert_eq!(first.len(), 3);
        assert_eq!(first[0].id, before_id);
        assert_eq!(first[1].id, extension_id);
        assert_eq!(first[2].plain_text(), "After");
        let after_id = first[2].id;

        model.append_markdown(" continued");
        let second = model.blocks();
        assert_eq!(second[0].id, before_id);
        assert_eq!(second[1].id, extension_id);
        assert_eq!(second[2].id, after_id);
        assert_eq!(second[2].plain_text(), "After continued");
        assert_eq!(model.last_update().reused_prefix_blocks, 2);
    }

    #[test]
    fn replacement_diagnostics_include_removed_block_ids() {
        let model = RichDocumentModel::from_markdown("# Heading\n\nParagraph");
        let removed = model.blocks()[1].id;
        model.set_markdown("# Heading");
        assert!(model.last_update().changed_block_ids.contains(&removed));
    }

    #[test]
    fn basic_highlighter_handles_code_and_diff_tokens() {
        let rust = BasicSyntaxHighlighter.highlight(Some("rust"), "let value = 42; // count");
        assert!(
            rust.iter()
                .any(|span| span.kind == RichSyntaxTokenKind::Keyword)
        );
        assert!(
            rust.iter()
                .any(|span| span.kind == RichSyntaxTokenKind::Number)
        );
        assert!(
            rust.iter()
                .any(|span| span.kind == RichSyntaxTokenKind::Comment)
        );

        let diff = BasicSyntaxHighlighter.highlight(Some("diff"), "@@ -1 +1 @@\n-old\n+new\n");
        assert!(
            diff.iter()
                .any(|span| span.kind == RichSyntaxTokenKind::Header)
        );
        assert!(
            diff.iter()
                .any(|span| span.kind == RichSyntaxTokenKind::Removed)
        );
        assert!(
            diff.iter()
                .any(|span| span.kind == RichSyntaxTokenKind::Added)
        );
    }
}
