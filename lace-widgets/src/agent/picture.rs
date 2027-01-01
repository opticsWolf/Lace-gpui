//! Pictures in a transcript: what an entry says of one, the bytes once the
//! host has them, and the card that shows it.
//!
//! An entry only names its pictures ([`Picture`]). Once a row with one is
//! drawn, the view asks its host for the bytes
//! ([`TranscriptEvent::FetchPicture`]) and gets them back with
//! [`TranscriptView::supply_picture`]. The card has its size from the start,
//! so nothing moves when the picture arrives. Pictures long out of sight are
//! dropped again, and asked for when they are next shown.
//!
//! An SVG is drawn as a picture: no scripts run, and one that wants anything
//! from outside its own file is not shown.
//!
//! [`TranscriptEvent::FetchPicture`]: super::TranscriptEvent::FetchPicture
//! [`TranscriptView::supply_picture`]: super::TranscriptView::supply_picture

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::gpui::{
    AnyElement, ClipboardItem, Context, ElementId, Image, ImageFormat, InteractiveElement,
    IntoElement, ObjectFit, ParentElement, Role as AccessRole, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, div, img, prelude::FluentBuilder, px, white,
};

use super::transcript::{Entry, TranscriptEvent, TranscriptView, format_bytes};
use crate::controls::ToolButton;
use crate::icons::{self, Svg};
use crate::style::paint;
use crate::style::{LaceStyle, hsla};

/// Bytes of pictures a transcript keeps, at most, beyond those on screen.
pub const PICTURE_BUDGET: usize = 48 * 1024 * 1024;
/// Pixels in a picture that is shown, at most.
pub const MAX_PIXELS: u64 = 50_000_000;
/// A card's picture is this high at most, px; enlarged, it has the second.
const CARD_H: f32 = 260.0;
const LARGE_H: f32 = 900.0;
/// A card's picture is this wide at most until enlarged, px.
const CARD_W: f32 = 480.0;
/// A card is this wide at least, px: room for its name and buttons.
const MIN_W: f32 = 180.0;
/// The room kept for a picture whose size is not known, px.
const UNKNOWN: (u32, u32) = (320, 200);

/// A picture an entry shows, without its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// The host's key for its bytes: the same key is the same picture.
    pub key: SharedString,
    /// What it is called.
    pub name: SharedString,
    /// Its type (`image/png`, `image/svg+xml`, …).
    pub mime: SharedString,
    /// Its size in bytes.
    pub size: u64,
    /// Its own width in pixels, 0 when not known.
    pub width: u32,
    /// Its own height in pixels, 0 when not known.
    pub height: u32,
}

impl Picture {
    /// Its dimensions and size in words.
    pub fn detail(&self) -> String {
        let bytes = format_bytes(self.size);
        match (self.width, self.height) {
            (0, _) | (_, 0) => bytes,
            (w, h) => format!("{w} × {h} · {bytes}"),
        }
    }
}

/// What the bytes of a picture say about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureInfo {
    /// Its type.
    pub mime: &'static str,
    /// Its width in pixels, 0 when an SVG gives none.
    pub width: u32,
    /// Its height in pixels, 0 when an SVG gives none.
    pub height: u32,
}

/// Read the type and dimensions of a PNG, JPEG, GIF, WebP or SVG from its
/// bytes, whatever its name says. `None` for anything else.
pub fn read_picture(bytes: &[u8]) -> Option<PictureInfo> {
    use imagesize::ImageType;
    let mime = match imagesize::image_type(bytes) {
        Ok(ImageType::Png) => "image/png",
        Ok(ImageType::Jpeg) => "image/jpeg",
        Ok(ImageType::Gif) => "image/gif",
        Ok(ImageType::Webp) => "image/webp",
        _ => {
            let tag = svg_tag(std::str::from_utf8(bytes).ok()?)?;
            let (width, height) = svg_size(tag);
            return Some(PictureInfo { mime: "image/svg+xml", width, height });
        }
    };
    let size = imagesize::blob_size(bytes).ok()?;
    Some(PictureInfo {
        mime,
        width: size.width.try_into().ok()?,
        height: size.height.try_into().ok()?,
    })
}

/// The opening tag of the `<svg>` that is *text*'s first element.
fn svg_tag(text: &str) -> Option<&str> {
    let mut rest = text.trim_start_matches('\u{feff}').trim_start();
    loop {
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = &after[after.find("-->")? + 3..];
        } else if rest.starts_with("<?") || rest.starts_with("<!") {
            rest = &rest[rest.find('>')? + 1..];
        } else {
            break;
        }
        rest = rest.trim_start();
    }
    let tag = &rest[..rest.find('>')?];
    let name = tag.strip_prefix("<svg")?;
    (name.is_empty() || name.starts_with(|c: char| c.is_whitespace() || c == '/')).then_some(tag)
}

/// The value of *name* in *tag*.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(at) = tag[from..].find(name) {
        let start = from + at;
        from = start + name.len();
        if !tag[..start].ends_with(char::is_whitespace) {
            continue;
        }
        let Some(value) = tag[from..].trim_start().strip_prefix('=') else { continue };
        let value = value.trim_start();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let value = &value[1..];
        return Some(&value[..value.find(quote)?]);
    }
    None
}

/// The size an SVG's opening tag gives, 0 for what it does not.
fn svg_size(tag: &str) -> (u32, u32) {
    let length = |name| {
        let value = attribute(tag, name)?.trim();
        value.strip_suffix("px").unwrap_or(value).trim().parse::<f32>().ok()
    };
    let (w, h) = match (length("width"), length("height")) {
        (Some(w), Some(h)) => (w, h),
        _ => {
            let view: Vec<f32> = attribute(tag, "viewBox")
                .unwrap_or_default()
                .split([' ', ','])
                .filter_map(|n| n.trim().parse().ok())
                .collect();
            match view[..] {
                [_, _, w, h] => (w, h),
                _ => (0.0, 0.0),
            }
        }
    };
    (w.round().clamp(0.0, 1e6) as u32, h.round().clamp(0.0, 1e6) as u32)
}

/// Whether an SVG stays within its own file: it links to its own parts and to
/// pictures it carries, and declares no entities.
pub fn svg_is_self_contained(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.contains("<!entity") || lower.contains("@import") {
        return false;
    }
    let inside = |target: &str| {
        let target = target.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '"' | '\''));
        target.starts_with('#') || target.starts_with("data:")
    };
    // `url(…)` in styles and attributes.
    if lower.split("url(").skip(1).any(|rest| !inside(rest)) {
        return false;
    }
    // `href` of what is loaded. A link (`<a>`) is not followed, only drawn.
    lower.split('<').skip(1).all(|tag| {
        let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
        let name = tag.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or_default();
        if name.is_empty() || name == "a" || name.starts_with(['!', '?']) {
            return true;
        }
        tag.split("href").skip(1).all(|rest| match rest.trim_start().strip_prefix('=') {
            Some(target) => inside(target),
            None => true,
        })
    })
}

/// *bytes* as a picture that can be drawn, or why not.
fn drawable(bytes: Vec<u8>) -> Result<Image, SharedString> {
    let info = read_picture(&bytes).ok_or("This file is not a picture that can be shown.")?;
    if u64::from(info.width) * u64::from(info.height) > MAX_PIXELS {
        return Err("This picture is too large to show. You can save it.".into());
    }
    let format = match info.mime {
        "image/png" => ImageFormat::Png,
        "image/jpeg" => ImageFormat::Jpeg,
        "image/gif" => ImageFormat::Gif,
        "image/webp" => ImageFormat::Webp,
        _ => {
            if !std::str::from_utf8(&bytes).is_ok_and(svg_is_self_contained) {
                return Err("This drawing links to files outside itself, so it is not shown. You can save it.".into());
            }
            ImageFormat::Svg
        }
    };
    Ok(Image::from_bytes(format, bytes))
}

/// Where a picture's bytes stand.
#[derive(Clone, Debug)]
enum Load {
    Asked,
    Ready(Arc<Image>),
    /// The bytes are here but not to be drawn.
    Refused(Arc<Vec<u8>>, SharedString),
    Failed(SharedString),
}

impl Load {
    fn bytes(&self) -> usize {
        match self {
            Load::Ready(image) => image.bytes.len(),
            Load::Refused(bytes, _) => bytes.len(),
            _ => 0,
        }
    }
}

/// A view's pictures, by key.
#[derive(Default)]
pub(super) struct Pictures {
    loads: HashMap<SharedString, (Load, u64)>,
    /// Counts the view's drawings, to tell which pictures it last drew.
    drawing: u64,
    enlarged: std::collections::HashSet<(super::EntryId, usize)>,
}

impl Pictures {
    /// The view is drawn anew.
    pub(super) fn begin(&mut self) {
        self.drawing += 1;
    }

    pub(super) fn clear(&mut self) {
        *self = Pictures::default();
    }

    /// *key* is drawn. Returns whether its bytes are to be asked for.
    fn draw(&mut self, key: &SharedString) -> bool {
        let drawing = self.drawing;
        match self.loads.get_mut(key) {
            Some((_, last)) => {
                *last = drawing;
                false
            }
            None => {
                self.loads.insert(key.clone(), (Load::Asked, drawing));
                true
            }
        }
    }

    /// Keep *load* for *key*, dropping what was drawn longest ago while there
    /// is more than the budget.
    fn keep(&mut self, key: SharedString, load: Load) {
        let drawing = self.loads.get(&key).map_or(self.drawing, |(_, last)| *last);
        self.loads.insert(key.clone(), (load, drawing));
        let mut held: usize = self.loads.values().map(|(load, _)| load.bytes()).sum();
        while held > PICTURE_BUDGET {
            let oldest = self
                .loads
                .iter()
                .filter(|(k, (load, last))| **k != key && load.bytes() > 0 && last + 1 < self.drawing)
                .min_by_key(|(_, (_, last))| *last)
                .map(|(k, (load, _))| (k.clone(), load.bytes()));
            let Some((oldest, bytes)) = oldest else { break };
            self.loads.remove(&oldest);
            held -= bytes;
        }
    }
}

impl TranscriptView {
    /// Set the pictures an entry shows.
    pub fn set_pictures(
        &mut self,
        id: super::EntryId,
        pictures: Vec<Picture>,
        cx: &mut Context<Self>,
    ) -> Result<(), super::TranscriptError> {
        self.model.set_pictures(id, pictures)?;
        self.changed(id, cx);
        Ok(())
    }

    /// Give the bytes a [`TranscriptEvent::FetchPicture`] asked for. Bytes that
    /// cannot be shown say why in the picture's place.
    pub fn supply_picture(&mut self, key: &str, bytes: Vec<u8>, cx: &mut Context<Self>) {
        let load = match drawable(bytes.clone()) {
            Ok(image) => Load::Ready(Arc::new(image)),
            Err(why) => Load::Refused(Arc::new(bytes), why),
        };
        self.pictures.keep(key.to_string().into(), load);
        cx.notify();
    }

    /// Say that a picture's bytes could not be had, and why.
    pub fn fail_picture(&mut self, key: &str, why: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.pictures.keep(key.to_string().into(), Load::Failed(why.into()));
        cx.notify();
    }

    /// Whether the picture `key` has its bytes and can be drawn.
    pub fn has_picture(&self, key: &str) -> bool {
        matches!(self.pictures.loads.get(key), Some((Load::Ready(_), _)))
    }

    fn save_picture(&self, picture: &Picture, cx: &mut Context<Self>) {
        let bytes = match self.pictures.loads.get(&picture.key) {
            Some((Load::Ready(image), _)) => Arc::new(image.bytes.clone()),
            Some((Load::Refused(bytes, _), _)) => bytes.clone(),
            _ => return,
        };
        cx.emit(TranscriptEvent::SavePicture { picture: picture.clone(), bytes });
    }

    /// The cards of an entry's pictures, asking for the ones not here yet.
    pub(super) fn render_pictures(
        &mut self,
        entry: &Entry,
        style: &LaceStyle,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if entry.pictures.is_empty() {
            return None;
        }
        let cards: Vec<AnyElement> = entry
            .pictures
            .iter()
            .enumerate()
            .map(|(ix, picture)| {
                if self.pictures.draw(&picture.key) {
                    let (wanted, view) = (picture.clone(), cx.entity().downgrade());
                    // Outside this drawing, so a host may answer at once.
                    cx.defer(move |cx| {
                        let _ = view.update(cx, |_, cx| cx.emit(TranscriptEvent::FetchPicture(wanted)));
                    });
                }
                self.render_card(entry.id, ix, picture, style, cx)
            })
            .collect();
        Some(div().w_full().flex().flex_wrap().gap(px(8.)).pt(px(2.)).children(cards).into_any_element())
    }

    fn render_card(
        &self,
        id: super::EntryId,
        ix: usize,
        picture: &Picture,
        style: &LaceStyle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = &style.active;
        let load = self.pictures.loads.get(&picture.key).map_or(&Load::Asked, |(load, _)| load);
        let large = self.pictures.enlarged.contains(&(id, ix));
        let (w, h) = card_size(picture, large);
        let named = |what: &str| {
            ElementId::from(SharedString::from(format!("transcript-picture-{what}-{}-{ix}", id.0)))
        };
        let note = |text: SharedString| {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p(px(12.))
                .text_size(px(style.small_font_size))
                .text_color(hsla(p.placeholder))
                .child(text)
                .into_any_element()
        };
        let inner = match load {
            Load::Asked => note("Loading…".into()),
            Load::Failed(why) | Load::Refused(_, why) => note(why.clone()),
            Load::Ready(image) => {
                let broken = {
                    let (size, color) = (style.small_font_size, hsla(p.placeholder));
                    move || {
                        div()
                            .p(px(12.))
                            .text_size(px(size))
                            .text_color(color)
                            .child("This picture is damaged and cannot be shown.")
                            .into_any_element()
                    }
                };
                img(image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain)
                    .with_fallback(broken)
                    .into_any_element()
            }
        };
        let ready = matches!(load, Load::Ready(_));
        let small = w <= CARD_W && h <= CARD_H && picture.width as f32 <= w && picture.height as f32 <= h;
        let frame = div()
            .id(named("frame"))
            .role(AccessRole::Image)
            .aria_label(SharedString::from(format!("{}, {}", picture.name, picture.detail())))
            .debug_selector(move || format!("transcript-picture-{}-{ix}", id.0))
            .w_full()
            .map(|d| if picture.width > 0 && picture.height > 0 {
                d.aspect_ratio(w / h)
            } else {
                d.h(px(h))
            })
            .overflow_hidden()
            // Many drawings are dark lines on nothing: give them paper.
            .bg(if ready { white() } else { hsla(p.base) })
            .child(inner)
            .when(ready && !small, |d| {
                d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                    if !this.pictures.enlarged.remove(&(id, ix)) {
                        this.pictures.enlarged.insert((id, ix));
                    }
                    this.changed(id, cx);
                }))
            });

        let button = |what: &'static str, label: &'static str, svg: &'static [u8]| {
            let icon = icons::icon(Svg::from(svg), 14.0)(hsla(p.text));
            ToolButton::new(named(what), label).icon(icon).auto_raise()
        };
        let copy = match load {
            Load::Ready(image) => {
                let image = image.clone();
                let copy = button("copy", "Copy", include_bytes!("../icons/copy.svg"))
                    .on_click(move |_, cx| cx.write_to_clipboard(clipboard(&image)));
                Some(tipped(named("copy-tip"), copy, "Copy the picture"))
            }
            _ => None,
        };
        let save = (load.bytes() > 0).then(|| {
            let (view, picture) = (cx.entity().downgrade(), picture.clone());
            let save = button("save", "Save as", include_bytes!("../icons/download.svg"))
                .on_click(move |_, cx| {
                    let _ = view.update(cx, |this, cx| this.save_picture(&picture, cx));
                });
            tipped(named("save-tip"), save, "Save the picture as a file")
        });
        div()
            .flex()
            .flex_col()
            .w(px(w.max(MIN_W)))
            .max_w_full()
            .rounded(px(style.control_radius))
            .border_1()
            .border_color(hsla(paint::mix(p.window, p.text, 0.18)))
            .overflow_hidden()
            .child(frame)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(8.))
                    .pr(px(2.))
                    .min_h(px(style.control_height))
                    .bg(hsla(p.window))
                    .text_size(px(style.small_font_size))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(hsla(p.text))
                            .child(picture.name.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(hsla(p.placeholder))
                            .child(SharedString::from(picture.detail())),
                    )
                    .children(copy)
                    .children(save),
            )
            .into_any_element()
    }
}

/// *button* with what it does as a tooltip.
fn tipped(id: ElementId, button: ToolButton, tip: &'static str) -> AnyElement {
    div()
        .id(id)
        .flex_none()
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx)
        })
        .child(button)
        .into_any_element()
}

/// The room a picture gets: its own size, no larger than a card.
fn card_size(picture: &Picture, large: bool) -> (f32, f32) {
    let (w, h) = match (picture.width, picture.height) {
        (0, _) | (_, 0) => UNKNOWN,
        size => size,
    };
    let (w, h) = (w as f32, h as f32);
    let (max_w, max_h) = if large { (f32::MAX, LARGE_H) } else { (CARD_W, CARD_H) };
    let scale = (max_w / w).min(max_h / h).min(1.0);
    ((w * scale).max(1.0), (h * scale).max(1.0))
}

/// *image* for the clipboard: an SVG goes as its text, which programs take.
fn clipboard(image: &Image) -> ClipboardItem {
    match image.format {
        ImageFormat::Svg => {
            ClipboardItem::new_string(String::from_utf8_lossy(&image.bytes).into_owned())
        }
        _ => ClipboardItem::new_image(image),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A PNG of one pixel.
    pub(in crate::agent) const DOT: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0, 0,
        0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 0x0d, 0x49, 0x44, 0x41,
        0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0, 5, 0, 1, 0xff, 0x89, 0x99, 0x3d,
        0x1d, 0, 0, 0, 0, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    #[test]
    fn bytes_say_what_a_picture_is() {
        assert_eq!(read_picture(DOT), Some(PictureInfo { mime: "image/png", width: 1, height: 1 }));
        let svg = |text: &str| read_picture(text.as_bytes()).map(|i| (i.mime, i.width, i.height));
        let kind = "image/svg+xml";
        assert_eq!(svg("<svg width='40px' height=\"30\"/>"), Some((kind, 40, 30)));
        assert_eq!(
            svg("<?xml version='1.0'?>\n<!-- a > b -->\n<svg viewBox=\"0 0 8.4 9\" stroke-width=\"2\"><g/></svg>"),
            Some((kind, 8, 9))
        );
        assert_eq!(svg("<svg width=\"100%\" height=\"100%\"></svg>"), Some((kind, 0, 0)));
        for other in ["", "<html><svg/></html>", "<svgx/>", "{}", "GIF"] {
            assert_eq!(svg(other), None, "{other}");
        }
    }

    #[test]
    fn a_drawing_stays_within_its_file() {
        for good in [
            "<svg><use href=\"#a\"/><rect fill=\"url(#g)\"/></svg>",
            "<svg><image xlink:href=\"data:image/png;base64,AA\"/></svg>",
            "<svg><a href=\"https://example.org\"><text>x</text></a></svg>",
            "<svg xmlns:xlink='http://www.w3.org/1999/xlink'><text>href = x</text></svg>",
        ] {
            assert!(svg_is_self_contained(good), "{good}");
        }
        for bad in [
            "<svg><image href=\"C:/secret.png\"/></svg>",
            "<svg><IMAGE\nxlink:href = 'https://example.org/x.png'/></svg>",
            "<svg><use href=\"other.svg#a\"/></svg>",
            "<svg><rect style=\"fill:url('https://example.org/#g')\"/></svg>",
            "<svg><style>@import 'x.css';</style></svg>",
            "<!DOCTYPE svg [<!ENTITY a SYSTEM 'x'>]><svg/>",
        ] {
            assert!(!svg_is_self_contained(bad), "{bad}");
            assert!(drawable(bad.as_bytes().to_vec()).is_err());
        }
    }

    fn picture(width: u32, height: u32) -> Picture {
        Picture {
            key: "k".into(),
            name: "p.png".into(),
            mime: "image/png".into(),
            size: 2048,
            width,
            height,
        }
    }

    #[test]
    fn a_card_keeps_the_shape_and_never_enlarges_a_small_picture() {
        assert_eq!(card_size(&picture(16, 16), false), (16.0, 16.0));
        assert_eq!(card_size(&picture(960, 480), false), (480.0, 240.0));
        assert_eq!(card_size(&picture(520, 1040), false), (130.0, 260.0));
        assert_eq!(card_size(&picture(960, 480), true), (960.0, 480.0));
        assert_eq!(card_size(&picture(0, 10), false), (320.0, 200.0));
        assert_eq!(picture(640, 480).detail(), "640 × 480 · 2.0 KiB");
        assert_eq!(picture(0, 0).detail(), "2.0 KiB");
    }

    #[test]
    fn pictures_out_of_sight_make_room_for_new_ones() {
        let mut held = Pictures::default();
        let big = || Load::Refused(Arc::new(vec![0; PICTURE_BUDGET / 2]), "".into());
        for key in ["a", "b", "c"] {
            held.begin();
            held.begin();
            assert!(held.draw(&key.into()));
            held.keep(key.into(), big());
        }
        assert!(held.draw(&"a".into()), "the oldest is asked for again");
        assert!(!held.draw(&"b".into()) && !held.draw(&"c".into()));
        // All on screen: none is dropped.
        held.keep("a".into(), big());
        assert_eq!(held.loads.len(), 3);
    }
}
