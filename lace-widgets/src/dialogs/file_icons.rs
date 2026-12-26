//! The icons of files and folders: on Windows the ones Explorer shows, read
//! from the system at the size they are drawn; elsewhere Lace's own.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::gpui::{
    div, img, px, AnyElement, App, Global, Hsla, IntoElement, ParentElement, RenderImage, Styled, Window,
};

use crate::icons;

/// The side of an icon, px, at font scale 1.
const SIDE: f32 = 16.0;

/// Whether the system has icons to ask for.
pub(super) const NATIVE: bool = cfg!(windows);

/// What an icon belongs to: files of one kind share theirs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum IconKey {
    /// Any folder without an icon of its own.
    Folder,
    /// Any file with this extension (lower case, may be empty).
    Kind(String),
    /// One file, folder or drive.
    Path(PathBuf),
}

impl IconKey {
    /// The key of the entry at `path`; `own` for a folder that may have an
    /// icon of its own.
    pub(super) fn of(path: &Path, folder: bool, own: bool) -> Self {
        // Kinds whose files each bring an icon.
        const EACH: [&str; 7] = ["exe", "ico", "lnk", "url", "scr", "cur", "appref-ms"];
        if folder {
            return if own { Self::Path(path.into()) } else { Self::Folder };
        }
        let kind = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if EACH.contains(&kind.as_str()) { Self::Path(path.into()) } else { Self::Kind(kind) }
    }
}

/// The icons read so far, by what they belong to and their side in device
/// pixels; `None` for one the system could not give.
#[derive(Default)]
pub(super) struct FileIcons(HashMap<(IconKey, u32), Option<Arc<RenderImage>>>);

impl Global for FileIcons {}

impl FileIcons {
    pub(super) fn has(&self, key: &IconKey, side: u32) -> bool {
        self.0.contains_key(&(key.clone(), side))
    }

    pub(super) fn put(&mut self, key: IconKey, side: u32, icon: Option<Arc<RenderImage>>) {
        self.0.insert((key, side), icon);
    }

    /// Let go of the icons of single files: there is no end to those. The
    /// kinds' stay for the next dialog.
    pub(super) fn drop_single(cx: &mut App) {
        let Some(icons) = cx.try_global::<Self>() else { return };
        let single = |key: &IconKey| matches!(key, IconKey::Path(_));
        let gone: Vec<_> = icons.0.iter().filter(|((k, _), _)| single(k)).filter_map(|(_, i)| i.clone()).collect();
        cx.global_mut::<Self>().0.retain(|(k, _), _| !single(k));
        for icon in gone {
            cx.drop_image(icon, None);
        }
    }
}

/// The side in device pixels of an icon in `window` at font scale `k`.
pub(super) fn side(k: f32, window: &Window) -> u32 {
    (SIDE * k * window.scale_factor()).round().max(1.0) as u32
}

/// The icon of `key`; `svg` in `tint` where the system has none.
pub(super) fn icon(key: &IconKey, svg: &'static [u8], tint: Hsla, k: f32, window: &Window, cx: &App) -> AnyElement {
    if NATIVE {
        let found = cx.try_global::<FileIcons>().and_then(|i| i.0.get(&(key.clone(), side(k, window))));
        match found {
            Some(Some(icon)) => return img(icon.clone()).flex_none().size(px(SIDE * k)).into_any_element(),
            // On its way: no other icon flashes up first.
            None => return div().flex_none().size(px(SIDE * k)).into_any_element(),
            Some(None) => {}
        }
    }
    div().flex_none().child(icons::element(&Arc::from(svg), SIDE * k, tint)).into_any_element()
}

/// Read the icons of `paths` from the system, `side` device pixels wide. Not
/// for the main thread: a drive may have to wake up first.
#[cfg(windows)]
pub(super) fn read(paths: Vec<PathBuf>, side: u32) -> Vec<Option<Arc<RenderImage>>> {
    let count = paths.len();
    // The shell wants a thread set up its way, which one of the pool's may
    // not be.
    std::thread::spawn(move || {
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
        // SAFETY: this thread is new and ends here; each successful set-up is
        // undone once.
        let ready = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        let icons = paths.iter().map(|p| shell_icon(p, side)).collect();
        if ready {
            unsafe { CoUninitialize() };
        }
        icons
    })
    .join()
    .unwrap_or_else(|_| vec![None; count])
}

#[cfg(not(windows))]
pub(super) fn read(paths: Vec<PathBuf>, _: u32) -> Vec<Option<Arc<RenderImage>>> {
    vec![None; paths.len()]
}

/// Explorer's icon for `path`.
#[cfg(windows)]
fn shell_icon(path: &Path, side: u32) -> Option<Arc<RenderImage>> {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS,
    };
    use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY};

    let edge = i32::try_from(side).ok()?;
    let mut pixels = vec![0u8; side as usize * side as usize * 4];
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: edge,
            // Negative: the first row is the top one.
            biHeight: -edge,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: the bitmap and the device context are this function's own and
    // freed once; `pixels` holds the `side` rows of `side` 4-byte pixels that
    // `info` asks for.
    let rows = unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let bitmap = item.GetImage(SIZE { cx: edge, cy: edge }, SIIGBF_ICONONLY).ok()?;
        let dc = CreateCompatibleDC(None);
        let rows = GetDIBits(dc, bitmap, 0, side, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap.into());
        rows
    };
    if rows != edge || pixels.iter().skip(3).step_by(4).all(|a| *a == 0) {
        return None;
    }
    // GPUI takes blue, green, red as the system gives them, but not already
    // multiplied by the opacity.
    for p in pixels.as_chunks_mut::<4>().0 {
        let a = u32::from(p[3]);
        if a > 0 && a < 255 {
            for c in &mut p[..3] {
                *c = (u32::from(*c) * 255 / a).min(255) as u8;
            }
        }
    }
    let buffer = image::RgbaImage::from_raw(side, side, pixels)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_of_a_kind_share_an_icon_and_programs_have_their_own() {
        let of = |p: &str| IconKey::of(Path::new(p), false, false);
        assert_eq!(of("a/x.JSON"), of("b/y.json"));
        assert_ne!(of("a/x.json"), of("a/x.txt"));
        assert_ne!(of("a/x.exe"), of("a/y.exe"));
        assert_eq!(IconKey::of(Path::new("a"), true, false), IconKey::Folder);
        assert_ne!(IconKey::of(Path::new("a"), true, true), IconKey::Folder);
    }

    #[cfg(windows)]
    #[test]
    fn the_system_gives_icons_at_the_size_asked_for() {
        let here = std::env::current_dir().unwrap();
        let icons = read(vec![here.clone(), here.join("Cargo.toml"), here.join("no such file")], 20);
        for icon in &icons[..2] {
            let size = icon.as_ref().expect("an icon").size(0);
            assert_eq!((size.width.0, size.height.0), (20, 20));
        }
        assert!(icons[2].is_none());
    }
}
