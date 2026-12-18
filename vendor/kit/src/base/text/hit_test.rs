//! Hit testing what a [`TextViewState`] last painted against its Markdown
//! source: the source position under a window point, and where a source
//! position showed.
//!
//! Both read what the view recorded as it painted, the same painted text a
//! selection is projected onto, so they lay nothing out of their own. A view
//! records it only once it is [hit-testable](TextViewState::hit_testable).
//!
//! Painted text is known by the inline state it was painted from, and the
//! source each rendered character came from by the same index
//! [`RenderedText::range_for_source`](super::RenderedText::range_for_source)
//! reads.
//!
//! [`TextViewState`]: super::TextViewState

use std::ops::Range;

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    Pixels, Point, Window, point, size,
};

use super::{
    RenderedText,
    editor_host::CaretAffinity,
    inline::InlineSelectionProjection,
    range_highlight::{RenderedIndex, RunSpan},
    selection_adapter::{CopyProjection, PaintedHitTest, PaintedText},
};
use crate::base::GlobalState;

/// Where a window point falls in the Markdown source of a
/// [`TextViewState`](super::TextViewState), as
/// [`source_offset_for_point`](super::TextViewState::source_offset_for_point)
/// finds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceHit {
    offset: usize,
    affinity: CaretAffinity,
    atom: Option<Range<usize>>,
}

impl SourceHit {
    /// The caret position nearest the point, as a UTF-8 byte offset of the
    /// source.
    pub fn offset(&self) -> usize {
        self.offset
    }

    /// The side of the caret position the point is on: at a soft wrap, the
    /// end of the upper row ([`CaretAffinity::Upstream`]) or the start of the
    /// lower one; at the end of a block, that block rather than the next.
    /// [`bounds_for_source_offset`] places the caret back on that side.
    ///
    /// [`bounds_for_source_offset`]: super::TextViewState::bounds_for_source_offset
    pub fn affinity(&self) -> CaretAffinity {
        self.affinity
    }

    /// The source of the object under the point, when it is one drawn
    /// whole: an image, a custom inline node such as math, or a custom block
    /// such as a diagram. It has no caret positions inside, so the
    /// [`offset`](Self::offset) is at its start or end, whichever is nearer
    /// the point, and a selection takes it as one unit.
    pub fn atom(&self) -> Option<Range<usize>> {
        self.atom.clone()
    }
}

/// Lives as long as the element that painted a hit-testable view stays in
/// the window, as GPUI keeps an element's state.
pub(super) struct PaintedMarker;

/// An image outside an inline flow, which records where it painted for hit
/// testing; a flow records its images itself.
pub(super) struct PaintedImage {
    image: AnyElement,
    source: Range<usize>,
}

impl PaintedImage {
    pub(super) fn new(image: AnyElement, source: Range<usize>) -> Self {
        Self { image, source }
    }
}

impl Element for PaintedImage {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.image.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.image.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(view) = GlobalState::global(cx).text_view_state() {
            view.read(cx)
                .selection_adapter
                .register_image(bounds, self.source.clone());
        }
        self.image.paint(window, cx);
    }
}

/// A painted piece a point can hit.
enum Piece<'a> {
    Text(&'a InlineSelectionProjection),
    /// An object drawn whole, where it painted and the source it was drawn
    /// from.
    Atom(Bounds<Pixels>, Range<usize>),
}

impl Piece<'_> {
    fn bounds(&self) -> Bounds<Pixels> {
        match self {
            Self::Text(text) => text.hit_bounds(),
            Self::Atom(bounds, _) => *bounds,
        }
    }
}

/// Every piece the frame painted that maps to the source, in paint order.
fn pieces<'a>(
    frame: &'a PaintedText,
    hit_test: &'a PaintedHitTest,
    index: &'a RenderedIndex,
) -> impl Iterator<Item = Piece<'a>> {
    let atom = move |bounds: Bounds<Pixels>, key: Option<usize>| {
        let atom = index.atoms().iter().find(|atom| Some(atom.state) == key)?;
        Some(Piece::Atom(bounds, atom.source.clone()))
    };
    frame
        .copy_projections
        .iter()
        .filter_map(move |(projection, _)| match projection {
            CopyProjection::Text(text) => Some(Piece::Text(text)),
            CopyProjection::InlineObject(object) => atom(object.bounds(), object.key()),
            CopyProjection::CustomBlock(block) => atom(block.bounds(), Some(block.key())),
        })
        .chain(
            hit_test
                .images
                .iter()
                .map(|(bounds, source)| Piece::Atom(*bounds, source.clone())),
        )
}

/// How far `point` is from `bounds`, vertically and then horizontally, so
/// that the nearest row wins before the nearest piece on it.
fn distance(bounds: Bounds<Pixels>, point: Point<Pixels>) -> (Pixels, Pixels) {
    let outside = |at: Pixels, start: Pixels, end: Pixels| {
        if at < start {
            start - at
        } else if at > end {
            at - end
        } else {
            Pixels::ZERO
        }
    };
    (
        outside(point.y, bounds.top(), bounds.bottom()),
        outside(point.x, bounds.left(), bounds.right()),
    )
}

/// The caret at whichever edge of an object drawn whole is nearer `point`.
fn atom_edge(bounds: Bounds<Pixels>, source: &Range<usize>, point: Point<Pixels>) -> SourceHit {
    let (offset, affinity) = if point.x < bounds.center().x {
        (source.start, CaretAffinity::Downstream)
    } else {
        (source.end, CaretAffinity::Upstream)
    };
    SourceHit {
        offset,
        affinity,
        atom: None,
    }
}

/// The source position under `point`; see
/// [`TextViewState::source_offset_for_point`](super::TextViewState::source_offset_for_point).
pub(super) fn source_hit(
    frame: &PaintedText,
    hit_test: &PaintedHitTest,
    index: &RenderedIndex,
    point: Point<Pixels>,
) -> Option<SourceHit> {
    if !hit_test.bounds.contains(&point) {
        return None;
    }
    let mut pieces = pieces(frame, hit_test, index).collect::<Vec<_>>();

    // An object under the point is hit whole; the last painted is on top.
    if let Some((bounds, source)) = pieces.iter().rev().find_map(|piece| match piece {
        Piece::Atom(bounds, source) if bounds.contains(&point) => Some((*bounds, source)),
        _ => None,
    }) {
        return Some(SourceHit {
            atom: Some(source.clone()),
            ..atom_edge(bounds, source, point)
        });
    }

    // Otherwise the caret nearest the point, in the nearest piece that maps
    // to the source.
    pieces.sort_by(|a, b| {
        distance(a.bounds(), point)
            .partial_cmp(&distance(b.bounds(), point))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    pieces.iter().find_map(|piece| match piece {
        Piece::Atom(bounds, source) => Some(atom_edge(*bounds, source, point)),
        Piece::Text(text) => {
            let key = text.source_key()?;
            let run = index.runs().iter().find(|run| run.state == key)?;
            let (offset, affinity) = text.caret_at(point);
            let (offset, affinity) = source_offset(index, run, offset, affinity)?;
            Some(SourceHit {
                offset,
                affinity,
                atom: None,
            })
        }
    })
}

/// The source offset of a caret at `offset` of the text `run` holds: the
/// start of the source of the character after it for a downstream caret,
/// the end of the source of the character before it for an upstream one. A
/// caret at the start of the run is downstream and one at its end upstream,
/// so it stays in the run. Text the parser recorded no source for is
/// stepped over.
fn source_offset(
    index: &RenderedIndex,
    run: &RunSpan,
    offset: usize,
    affinity: CaretAffinity,
) -> Option<(usize, CaretAffinity)> {
    let rendered = run.rendered.start + offset.min(run.rendered.len());
    let affinity = if rendered == run.rendered.start {
        CaretAffinity::Downstream
    } else if rendered == run.rendered.end {
        CaretAffinity::Upstream
    } else {
        affinity
    };
    let segments = index.source_map();
    let after = || {
        segments
            .iter()
            .filter(|segment| {
                segment.rendered.end > rendered && segment.rendered.start < run.rendered.end
            })
            .min_by_key(|segment| segment.rendered.start)
            .map(|segment| {
                let offset = if segment.linear && segment.rendered.start <= rendered {
                    segment.source.start + (rendered - segment.rendered.start)
                } else {
                    segment.source.start
                };
                (offset, CaretAffinity::Downstream)
            })
    };
    let before = || {
        segments
            .iter()
            .filter(|segment| {
                segment.rendered.start < rendered && segment.rendered.end > run.rendered.start
            })
            .max_by_key(|segment| segment.rendered.start)
            .map(|segment| {
                let offset = if segment.linear && segment.rendered.end >= rendered {
                    segment.source.start + (rendered - segment.rendered.start)
                } else {
                    segment.source.end
                };
                (offset, CaretAffinity::Upstream)
            })
    };
    match affinity {
        CaretAffinity::Downstream => after().or_else(before),
        CaretAffinity::Upstream => before().or_else(after),
    }
}

/// What a caret at a source offset sits next to.
enum CaretTarget {
    /// Before the rendered character at this offset of the rendered text,
    /// or after the one ending there.
    Rendered(usize),
    /// At the start or the end of an image painted at these bounds.
    Image(Bounds<Pixels>),
}

/// What a caret at `offset` of the source sits next to: the first character
/// rendered from source at or after it for a downstream caret, the last
/// rendered from source at or before it for an upstream one. Without one
/// on that side, the other side's, with its affinity.
fn caret_target(
    index: &RenderedIndex,
    images: &[(Bounds<Pixels>, Range<usize>)],
    offset: usize,
    affinity: CaretAffinity,
) -> Option<(CaretTarget, CaretAffinity)> {
    let segments = index.source_map();
    let after = || {
        let text = segments.iter().filter_map(|segment| {
            let start = if segment.linear {
                (segment.source.end > offset).then(|| offset.max(segment.source.start))?
            } else {
                (segment.source.start >= offset).then_some(segment.source.start)?
            };
            let rendered = segment.rendered.start + (start - segment.source.start);
            Some((start, CaretTarget::Rendered(rendered)))
        });
        let images = images
            .iter()
            .filter(|(_, source)| source.start >= offset)
            .map(|(bounds, source)| (source.start, CaretTarget::Image(*bounds)));
        text.chain(images)
            .min_by_key(|(start, _)| *start)
            .map(|(_, target)| (target, CaretAffinity::Downstream))
    };
    let before = || {
        let text = segments.iter().filter_map(|segment| {
            let (end, rendered) = if segment.linear {
                let end =
                    (segment.source.start < offset).then(|| offset.min(segment.source.end))?;
                (end, segment.rendered.start + (end - segment.source.start))
            } else {
                let end = (segment.source.end <= offset).then_some(segment.source.end)?;
                (end, segment.rendered.end)
            };
            Some((end, CaretTarget::Rendered(rendered)))
        });
        let images = images
            .iter()
            .filter(|(_, source)| source.end <= offset)
            .map(|(bounds, source)| (source.end, CaretTarget::Image(*bounds)));
        text.chain(images)
            .max_by_key(|(end, _)| *end)
            .map(|(_, target)| (target, CaretAffinity::Upstream))
    };
    match affinity {
        CaretAffinity::Downstream => after().or_else(before),
        CaretAffinity::Upstream => before().or_else(after),
    }
}

/// A caret at the start (downstream) or end (upstream) of an object drawn
/// whole at `bounds`, as tall as the object.
fn atom_caret(bounds: Bounds<Pixels>, affinity: CaretAffinity) -> Bounds<Pixels> {
    let x = match affinity {
        CaretAffinity::Downstream => bounds.left(),
        CaretAffinity::Upstream => bounds.right(),
    };
    Bounds::new(
        point(x, bounds.top()),
        size(Pixels::ZERO, bounds.size.height),
    )
}

/// Where a caret at `offset` of the source showed; see
/// [`TextViewState::bounds_for_source_offset`](super::TextViewState::bounds_for_source_offset).
pub(super) fn caret_bounds(
    frame: &PaintedText,
    hit_test: &PaintedHitTest,
    text: &RenderedText,
    offset: usize,
    affinity: CaretAffinity,
) -> Option<Bounds<Pixels>> {
    let source = text.source();
    if offset > source.len() || !source.is_char_boundary(offset) {
        return None;
    }
    let index = text.index();
    let (target, affinity) = caret_target(index, &hit_test.images, offset, affinity)?;
    let rendered = match target {
        CaretTarget::Image(bounds) => return Some(atom_caret(bounds, affinity)),
        CaretTarget::Rendered(rendered) => rendered,
    };
    // The character the caret is next to: the one at `rendered` for a
    // downstream caret, the one ending there for an upstream one.
    let holds = |range: &Range<usize>| match affinity {
        CaretAffinity::Downstream => range.contains(&rendered),
        CaretAffinity::Upstream => range.start < rendered && rendered <= range.end,
    };

    if let Some(atom) = index.atoms().iter().find(|atom| holds(&atom.rendered)) {
        return frame
            .copy_projections
            .iter()
            .find_map(|(projection, _)| match projection {
                CopyProjection::InlineObject(object) if object.key() == Some(atom.state) => {
                    Some(object.bounds())
                }
                CopyProjection::CustomBlock(block) if block.key() == atom.state => {
                    Some(block.bounds())
                }
                _ => None,
            })
            .map(|bounds| atom_caret(bounds, affinity));
    }

    let run = index.runs().iter().find(|run| holds(&run.rendered))?;
    let offset = rendered - run.rendered.start;
    frame
        .copy_projections
        .iter()
        .find_map(|(projection, _)| match projection {
            CopyProjection::Text(text)
                if text.source_key() == Some(run.state) && text.paints_caret(offset, affinity) =>
            {
                text.caret_bounds(offset, affinity)
            }
            _ => None,
        })
}
