use crate::App;
use smithay_client_toolkit::{
    compositor::{CompositorState, FrameCallbackData, Region},
    dispatch2::Dispatch2,
    reexports::{
        client::{
            Connection, QueueHandle,
            globals::GlobalList,
            protocol::{wl_output::WlOutput, wl_shm::Format, wl_surface::WlSurface},
        },
        protocols::wp::{
            fractional_scale::v1::client::{
                wp_fractional_scale_manager_v1::{self, WpFractionalScaleManagerV1},
                wp_fractional_scale_v1::{self, WpFractionalScaleV1},
            },
            viewporter::client::{
                wp_viewport::{self, WpViewport},
                wp_viewporter::{self, WpViewporter},
            },
        },
    },
    shell::{
        WaylandSurface,
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerSurface},
    },
    shm::{
        Shm,
        slot::{Buffer, SlotPool},
    },
};
use std::cell::Cell;
use tiny_skia::{Color, PixmapMut};

/// Marks Wayland objects that never have anything to tell us.
pub struct Quiet;
pub struct ScaleOf(WlSurface);

impl Dispatch2<WpViewporter, App> for Quiet {
    fn event(
        &self,
        _: &mut App,
        _: &WpViewporter,
        _: wp_viewporter::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}
impl Dispatch2<WpViewport, App> for Quiet {
    fn event(
        &self,
        _: &mut App,
        _: &WpViewport,
        _: wp_viewport::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}
impl Dispatch2<WpFractionalScaleManagerV1, App> for Quiet {
    fn event(
        &self,
        _: &mut App,
        _: &WpFractionalScaleManagerV1,
        _: wp_fractional_scale_manager_v1::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}
impl Dispatch2<WpFractionalScaleV1, App> for ScaleOf {
    fn event(
        &self,
        app: &mut App,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            app.scale_changed(&self.0, scale as f32 / 120.0);
        }
    }
}

pub struct Screen {
    pub compositor: CompositorState,
    pub layers: LayerShell,
    pub shm: Shm,
    viewporter: Option<WpViewporter>,
    scales: Option<WpFractionalScaleManagerV1>,
}

impl Screen {
    pub fn new(globals: &GlobalList, qh: &QueueHandle<App>) -> Result<Self, String> {
        let missing = |what: &str| {
            format!("This desktop does not offer {what}, which the assistant needs to float.")
        };
        Ok(Self {
            compositor: CompositorState::bind(globals, qh).map_err(|_| missing("windows"))?,
            layers: LayerShell::bind(globals, qh)
                .map_err(|_| missing("floating windows (layer shell)"))?,
            shm: Shm::bind(globals, qh).map_err(|_| missing("shared memory"))?,
            viewporter: globals.bind(qh, 1..=1, Quiet).ok(),
            scales: globals.bind(qh, 1..=1, Quiet).ok(),
        })
    }
}

pub struct Spot {
    pub anchor: Anchor,
    /// top, right, bottom, left
    pub margin: (i32, i32, i32, i32),
}

/// Which part of a window takes the mouse; clicks anywhere else reach the window behind it.
pub enum Touch {
    Everywhere,
    /// left, top, width, height
    Only(i32, i32, i32, i32),
    Nowhere,
}

pub struct Panel {
    layer: LayerSurface,
    viewport: Option<WpViewport>,
    fraction: Option<WpFractionalScaleV1>,
    pool: SlotPool,
    buffers: Vec<Buffer>,
    size: (u32, u32),
    /// Counted from the left and the bottom, or from the top if it hangs from there.
    corner: Cell<(f32, f32, bool)>,
    pub scale: f32,
    pub configured: bool,
    pub waiting_for_frame: bool,
    pub takes_keyboard: bool,
    pub output: Option<WlOutput>,
}

impl Panel {
    pub fn open(
        screen: &Screen,
        qh: &QueueHandle<App>,
        output: Option<&WlOutput>,
        size: (u32, u32),
        spot: &Spot,
        keyboard: KeyboardInteractivity,
        touch: &Touch,
    ) -> Option<Self> {
        let surface = screen.compositor.create_surface(qh);
        let viewport = screen
            .viewporter
            .as_ref()
            .map(|v| v.get_viewport(&surface, qh, Quiet));
        let fraction = viewport
            .is_some()
            .then_some(screen.scales.as_ref())
            .flatten()
            .map(|s| s.get_fractional_scale(&surface, qh, ScaleOf(surface.clone())));
        let layer = screen.layers.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("quick-assistant"),
            output,
        );
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(keyboard);
        let pool = SlotPool::new((size.0 * size.1 * 4) as usize, &screen.shm).ok()?;
        let panel = Self {
            layer,
            viewport,
            fraction,
            pool,
            buffers: vec![],
            size,
            corner: Cell::default(),
            scale: 1.0,
            configured: false,
            waiting_for_frame: false,
            takes_keyboard: keyboard != KeyboardInteractivity::None,
            output: output.cloned(),
        };
        panel.place(size, spot);
        panel.touch(screen, touch);
        panel.layer.commit();
        Some(panel)
    }

    pub fn touch(&self, screen: &Screen, touch: &Touch) {
        let surface = self.layer.wl_surface();
        if let Touch::Everywhere = touch {
            return surface.set_input_region(None);
        }
        let Ok(region) = Region::new(&screen.compositor) else {
            return;
        };
        if let Touch::Only(left, top, width, height) = *touch {
            region.add(left, top, width, height);
        }
        surface.set_input_region(Some(region.wl_region()));
    }

    fn place(&self, size: (u32, u32), spot: &Spot) {
        let (top, right, bottom, left) = spot.margin;
        self.layer.set_size(size.0, size.1);
        self.layer.set_anchor(spot.anchor);
        self.layer.set_margin(top, right, bottom, left);
        let hangs = spot.anchor.contains(Anchor::TOP);
        self.corner
            .set((left as f32, if hangs { top } else { bottom } as f32, hangs));
    }

    pub fn move_to(&self, spot: &Spot) {
        self.place(self.size, spot);
    }

    pub fn drag_to(&self, spot: &Spot) {
        self.move_to(spot);
        self.layer.commit();
    }

    /// Its top left corner on a screen of this size.
    pub fn corner_on(&self, screen: (f32, f32)) -> (f32, f32) {
        let (left, away, hangs) = self.corner.get();
        (
            left,
            if hangs {
                away
            } else {
                screen.1 - away - self.height()
            },
        )
    }

    pub fn height(&self) -> f32 {
        self.size.1 as f32
    }

    pub fn resize(&mut self, size: (u32, u32), spot: &Spot) {
        if self.size != size {
            self.size = size;
            self.place(size, spot);
        }
    }

    pub fn share_keyboard(&self) {
        self.layer
            .set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
        self.layer.commit();
    }

    /// Lets clicks through and gives the keyboard back.
    pub fn step_aside(&self, screen: &Screen) {
        self.touch(screen, &Touch::Nowhere);
        self.refuse_keyboard();
    }

    pub fn refuse_keyboard(&self) {
        self.layer
            .set_keyboard_interactivity(KeyboardInteractivity::None);
        self.layer.commit();
    }

    pub fn is(&self, surface: &WlSurface) -> bool {
        self.layer.wl_surface() == surface
    }

    pub fn is_layer(&self, layer: &LayerSurface) -> bool {
        &self.layer == layer
    }

    pub fn show(&mut self, qh: &QueueHandle<App>, draw: impl FnOnce(&mut PixmapMut, f32)) {
        let width = (self.size.0 as f32 * self.scale).round() as i32;
        let height = (self.size.1 as f32 * self.scale).round() as i32;
        self.buffers
            .retain(|b| b.height() == height && b.stride() == width * 4);
        let free = self
            .buffers
            .iter()
            .position(|b| b.canvas(&mut self.pool).is_some());
        let at = match free {
            Some(at) => at,
            None => {
                let Ok((buffer, _)) =
                    self.pool
                        .create_buffer(width, height, width * 4, Format::Argb8888)
                else {
                    return;
                };
                self.buffers.push(buffer);
                self.buffers.len() - 1
            }
        };
        let Some(bytes) = self.buffers[at].canvas(&mut self.pool) else {
            return;
        };
        if let Some(mut canvas) = PixmapMut::from_bytes(bytes, width as u32, height as u32) {
            canvas.fill(Color::TRANSPARENT);
            draw(&mut canvas, self.scale);
        }
        for pixel in bytes.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let surface = self.layer.wl_surface();
        if let Some(viewport) = &self.viewport {
            viewport.set_destination(self.size.0 as i32, self.size.1 as i32);
        }
        surface.damage_buffer(0, 0, width, height);
        if self.buffers[at].attach_to(surface).is_ok() {
            self.ask_for_frame(qh);
        }
    }

    pub fn has_shown_something(&self) -> bool {
        !self.buffers.is_empty()
    }

    pub fn ask_for_frame(&mut self, qh: &QueueHandle<App>) {
        let surface = self.layer.wl_surface();
        surface.frame(qh, FrameCallbackData(surface.clone()));
        self.waiting_for_frame = true;
        self.layer.commit();
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        if let Some(fraction) = &self.fraction {
            fraction.destroy();
        }
        if let Some(viewport) = &self.viewport {
            viewport.destroy();
        }
    }
}
