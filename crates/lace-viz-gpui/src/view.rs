//! `SceneView`: paints a [`Scene`] from a [`Camera`] through a
//! [`ScenePresenter`], re-rendering only when the presentation key changes.
//!
//! The cache key is [`lace_viz::scene3d::presentation::RenderKey`]: scene
//! revision, camera, physical pixel size, background, render limits and the
//! effective actor materials. The element reuses the image across unrelated
//! window repaints and rebuilds it when these inputs change.

use std::sync::Arc;

use gpui_kit::{
    App, AsyncWindowContext, Bounds, Context, Corners, Element, ElementId, Entity, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Render, RenderImage, Size, Style, Window,
    relative,
};
use image::{Frame as ImageFrame, RgbaImage};
use lace_viz::scene3d::presentation::{RenderKey, physical_size};
use lace_viz::scene3d::raster::Frame as RasterFrame;
use lace_viz::scene3d::{Camera, Scene, SceneError};

use crate::presenter::{CpuRaster, Presented, ScenePresenter};

/// A GPUI view that fills its bounds with a rendered scene.
///
/// The view owns the scene, so mutate it through [`SceneView::scene_mut`] and
/// call `cx.notify()` on the owning entity to request a repaint; the key check
/// then decides whether the frame must be rebuilt.
pub struct SceneView {
    scene: Scene,
    camera: Camera,
    presenter: Box<dyn ScenePresenter>,
    /// Bumped when the presenter is replaced, so the cached frame is dropped.
    presenter_revision: u64,
    last_error: Option<String>,
}

impl SceneView {
    /// Creates a view over `scene`, seen from `camera`, rendered by `presenter`.
    pub fn new(scene: Scene, camera: Camera, presenter: impl ScenePresenter + 'static) -> Self {
        Self {
            scene,
            camera,
            presenter: Box::new(presenter),
            presenter_revision: 0,
            last_error: None,
        }
    }

    /// Creates a software-rendered view with a camera fitted to the scene bounds.
    #[must_use]
    pub fn fitted(scene: Scene) -> Self {
        let camera = scene.bounds().map_or_else(Camera::default, Camera::fitted);
        Self::new(scene, camera, CpuRaster::new())
    }

    /// The presented scene.
    #[must_use]
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// The presented scene, mutable.
    pub fn scene_mut(&mut self) -> &mut Scene {
        &mut self.scene
    }

    /// The camera the frame is rendered from.
    #[must_use]
    pub fn camera(&self) -> Camera {
        self.camera
    }

    /// Replaces the camera; the next paint re-renders if the view changed.
    pub fn set_camera(&mut self, camera: Camera) {
        self.camera = camera;
    }

    /// The camera, mutable, for a host that drives its own controls.
    pub fn camera_mut(&mut self) -> &mut Camera {
        &mut self.camera
    }

    /// Orbits around the target by the given radians.
    pub fn orbit(&mut self, d_azimuth: f32, d_elevation: f32) {
        self.camera.orbit(d_azimuth, d_elevation);
    }

    /// Dollies toward or away from the target by a multiplicative factor.
    pub fn dolly(&mut self, factor: f32) {
        self.camera.dolly(factor);
    }

    /// Pans the target in the view plane.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        self.camera.pan(dx, dy);
    }

    /// Refits the camera to the scene's current bounds.
    pub fn fit(&mut self) {
        if let Some(bounds) = self.scene.bounds() {
            self.camera = Camera::fitted(bounds);
        }
    }

    /// Why the last paint produced no new frame, if it failed.
    #[must_use]
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Replaces the presenter; the next paint drops the cached image and
    /// renders through the new transport.
    pub fn set_presenter(&mut self, presenter: impl ScenePresenter + 'static) {
        self.presenter = Box::new(presenter);
        self.presenter_revision = self.presenter_revision.wrapping_add(1);
        self.last_error = None;
    }

    /// A short description of the active presenter and transport.
    #[must_use]
    pub fn presenter_description(&self) -> String {
        self.presenter.describe()
    }

    /// Renders a frame without a window, for headless checks and thumbnails.
    ///
    /// # Errors
    ///
    /// Returns whatever the presentation key or the presenter rejects.
    pub fn render_frame(&mut self, width: u32, height: u32) -> Result<RasterFrame, SceneError> {
        RenderKey::new(&self.scene, self.camera, [width, height])?;
        self.presenter
            .frame(&self.scene, &self.camera, width, height)
    }

    fn present(&mut self, state: &mut FrameCache, size: [u32; 2], window: &mut Window) {
        if state.presenter != self.presenter_revision {
            // The cached image belongs to the previous presenter.
            state.evict(window);
            state.presenter = self.presenter_revision;
        }
        if let Some((key, _)) = &state.frame {
            match key.matches(&self.scene, self.camera, size) {
                Ok(true) => return,
                Ok(false) => {}
                Err(error) => {
                    state.evict(window);
                    self.last_error = Some(error.to_string());
                    return;
                }
            }
        }
        let key = match RenderKey::new(&self.scene, self.camera, size) {
            Ok(key) => key,
            Err(error) => {
                state.evict(window);
                self.last_error = Some(error.to_string());
                return;
            }
        };
        // Evict the old frame before rendering the new one: the window atlas
        // holds the old image until told otherwise, so every resize or orbit
        // would otherwise leak.
        state.evict(window);
        match self
            .presenter
            .present(&self.scene, &self.camera, size[0], size[1])
        {
            Ok(Presented::Frame(frame)) => match image_from_frame(frame) {
                Ok(image) => {
                    state.frame = Some((key, CachedFrame::Image(image)));
                    self.last_error = None;
                }
                Err(message) => self.last_error = Some(message),
            },
            #[cfg(all(windows, feature = "gpui-fast", feature = "shared-texture"))]
            Ok(Presented::DynamicTexture(texture)) => {
                // The presenter has already rendered and waited for the GPU.
                // Advance the dynamic texture version before painting it this
                // frame so cached scene content re-renders with the new image.
                match window.refresh_dynamic_texture(texture) {
                    Ok(()) => {
                        state.frame = Some((key, CachedFrame::DynamicTexture(texture)));
                        self.last_error = None;
                    }
                    Err(error) => {
                        self.last_error =
                            Some(format!("refreshing the shared texture failed: {error}"));
                    }
                }
            }
            Err(error) => self.last_error = Some(error.to_string()),
        }
    }
}

/// Wraps a rasterized frame as the GPUI image `paint_image` uploads.
fn image_from_frame(frame: RasterFrame) -> Result<Arc<RenderImage>, String> {
    let RasterFrame {
        width,
        height,
        rgba,
    } = frame;
    let buffer = RgbaImage::from_raw(width, height, rgba).ok_or_else(|| {
        format!("presenter returned an incomplete RGBA frame for {width}x{height}")
    })?;
    Ok(Arc::new(RenderImage::new(vec![ImageFrame::new(buffer)])))
}

impl Render for SceneView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        SceneFrame { view: cx.entity() }
    }
}

struct FrameCache {
    frame: Option<(RenderKey, CachedFrame)>,
    presenter: u64,
    window: AsyncWindowContext,
}

/// The cached, paintable output of the last presenter render.
enum CachedFrame {
    /// An RGBA frame uploaded into GPUI's image atlas.
    Image(Arc<RenderImage>),
    /// A GPU-written shared texture registered with gpui-fast's dynamic
    /// texture platform. Dropping this copy does not release the texture; its
    /// presenter owns the registration and releases it on replacement or drop.
    #[cfg(all(windows, feature = "gpui-fast", feature = "shared-texture"))]
    DynamicTexture(gpui_kit::DynamicTexture),
}

impl FrameCache {
    fn evict(&mut self, window: &mut Window) {
        if let Some((_, frame)) = self.frame.take() {
            match frame {
                CachedFrame::Image(image) => {
                    let _ = window.drop_image(image);
                }
                #[cfg(all(windows, feature = "gpui-fast", feature = "shared-texture"))]
                CachedFrame::DynamicTexture(_) => {}
            }
        }
    }
}

impl Drop for FrameCache {
    fn drop(&mut self) {
        if let Some((_, frame)) = self.frame.take() {
            match frame {
                CachedFrame::Image(image) => {
                    // GPUI drops unused element state during frame turnover. Wait until
                    // that update returns before re-entering the window to evict the image.
                    self.window
                        .spawn(async move |cx| {
                            let _ = cx.update(|window, _| window.drop_image(image));
                        })
                        .detach();
                }
                #[cfg(all(windows, feature = "gpui-fast", feature = "shared-texture"))]
                CachedFrame::DynamicTexture(_) => {}
            }
        }
    }
}

struct SceneFrame {
    view: Entity<SceneView>,
}

impl Element for SceneFrame {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::View(self.view.entity_id()))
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
        (
            window.request_layout(
                Style {
                    size: Size {
                        width: relative(1.0).into(),
                        height: relative(1.0).into(),
                    },
                    ..Style::default()
                },
                [],
                cx,
            ),
            (),
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let id = id.expect("SceneFrame has an element id");
        window.with_element_state(id, |state: Option<FrameCache>, window| {
            let mut state = state.unwrap_or_else(|| FrameCache {
                frame: None,
                presenter: 0,
                window: window.to_async(cx),
            });
            let size = physical_size(
                bounds.size.width.into(),
                bounds.size.height.into(),
                window.scale_factor(),
            );
            if let Some(size) = size {
                self.view
                    .update(cx, |view, _| view.present(&mut state, size, window));
                match &state.frame {
                    Some((_, CachedFrame::Image(image))) => {
                        let _ = window.paint_image(
                            bounds,
                            bounds,
                            Corners::default(),
                            image.clone(),
                            0,
                            false,
                        );
                    }
                    #[cfg(all(windows, feature = "gpui-fast", feature = "shared-texture"))]
                    Some((_, CachedFrame::DynamicTexture(texture))) => {
                        let _ = window.paint_dynamic_texture(bounds, *texture);
                    }
                    None => {}
                }
            } else {
                state.evict(window);
            }
            ((), state)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lace_viz::mesh::{DataSet, Field};
    use lace_viz::scene3d::{Actor, TransferFunction};

    fn scene() -> Scene {
        let dataset = DataSet::structured_grid("grid", [3; 3], [-1.0; 3], [1.0; 3])
            .unwrap()
            .with_field(Field::scalar(
                "p",
                (0..27).map(f64::from).collect::<Vec<f64>>(),
            ));
        Scene::new().with_actor(
            Actor::new(dataset).coloured_by("p", TransferFunction::viridis([0.0, 26.0])),
        )
    }

    #[test]
    fn raster_frames_become_gpui_images_with_rgba_bytes() {
        let image = image_from_frame(RasterFrame {
            width: 2,
            height: 3,
            rgba: vec![7; 24],
        })
        .unwrap();
        assert_eq!(image.frame_count(), 1);
        assert_eq!(image.as_bytes(0).map(<[u8]>::len), Some(24));
        let size = image.size(0);
        assert_eq!((size.width.0, size.height.0), (2, 3));
    }

    #[test]
    fn ragged_frames_are_rejected_instead_of_uploaded() {
        let error = image_from_frame(RasterFrame {
            width: 2,
            height: 2,
            rgba: vec![0; 15],
        })
        .unwrap_err();
        assert!(error.contains("2x2"), "{error}");
    }

    #[test]
    fn a_windowless_view_renders_through_its_presenter() {
        let mut view = SceneView::fitted(scene());
        let frame = view.render_frame(32, 16).unwrap();
        assert_eq!((frame.width, frame.height), (32, 16));
        assert_eq!(frame.rgba.len(), 32 * 16 * 4);
        assert!(view.last_error().is_none());
    }

    #[test]
    fn fitting_uses_the_scene_bounds_and_recovers_after_mutation() {
        let mut view = SceneView::fitted(scene());
        let fitted = view.camera();
        view.orbit(0.5, 0.1);
        assert_ne!(view.camera(), fitted);
        view.fit();
        assert_eq!(view.camera(), fitted);
    }

    #[cfg(feature = "wgpu")]
    #[test]
    fn switching_the_presenter_still_renders_through_the_view() {
        let mut view = SceneView::fitted(scene());
        assert_eq!(view.presenter_description(), "CPU raster");
        view.set_presenter(crate::WgpuPresenter::new());
        let frame = view.render_frame(24, 16).unwrap();
        assert_eq!((frame.width, frame.height), (24, 16));
        assert!(
            view.presenter_description().contains("offscreen")
                || view.presenter_description().contains("CPU")
        );
    }
}
