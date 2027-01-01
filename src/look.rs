//! Takes a picture of one screen. The desktop puts its pixels in a file that is never seen on disk; here they are
//! turned upright, made smaller and saved.
use smithay_client_toolkit::reexports::{
    client::{
        Connection, Dispatch, Proxy, QueueHandle, WEnum,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{
            wl_buffer::WlBuffer,
            wl_output::{self, Transform, WlOutput},
            wl_registry::WlRegistry,
            wl_shm::{Format, WlShm},
            wl_shm_pool::WlShmPool,
        },
    },
    protocols_wlr::screencopy::v1::client::{
        zwlr_screencopy_frame_v1::{self as frame, ZwlrScreencopyFrameV1 as Frame},
        zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 as Manager,
    },
};
use std::fs::File;
use std::io::{Read, Seek};
use std::os::fd::AsFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use tiny_skia::{IntSize, Pixmap};

type Problem = Box<dyn std::error::Error>;

/// Saves a picture of this screen as a PNG of this size.
pub fn take(screen: Option<&str>, size: (u32, u32), file: &Path) -> Result<(), Problem> {
    let (shot, turned) = shoot(screen, &file.with_extension("raw"))?;
    let pixels = shrink(&shot.upright(turned), size);
    let size = IntSize::from_wh(size.0, size.1).ok_or("the picture has no size")?;
    let picture = Pixmap::from_vec(pixels, size).ok_or("the picture has the wrong size")?;
    std::fs::write(file, picture.encode_png()?)?;
    Ok(())
}

#[derive(Default)]
struct Camera {
    /// What the desktop wants to fill: the kind of pixels, width, height, and bytes in a row.
    wants: Option<(WEnum<Format>, u32, u32, u32)>,
    is_upside_down: bool,
    is_taken: Option<bool>,
    screens: Vec<Screen>,
}

struct Screen {
    output: WlOutput,
    name: Option<String>,
    turned: Transform,
}

macro_rules! ignore_events {
    ($($object:ty, $data:ty);*) => {$(
        impl Dispatch<$object, $data> for Camera {
            fn event(
                _: &mut Self,
                _: &$object,
                _: <$object as Proxy>::Event,
                _: &$data,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }
    )*};
}
ignore_events!(WlRegistry, GlobalListContents; Manager, (); WlShm, (); WlShmPool, (); WlBuffer, ());

impl Dispatch<WlOutput, ()> for Camera {
    fn event(
        camera: &mut Self,
        output: &WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let screen = camera.screens.iter_mut().find(|s| s.output == *output);
        match (screen, event) {
            (Some(screen), wl_output::Event::Name { name }) => screen.name = Some(name),
            (Some(screen), wl_output::Event::Geometry { transform, .. }) => {
                screen.turned = transform.into_result().unwrap_or(Transform::Normal);
            }
            _ => {}
        }
    }
}

impl Dispatch<Frame, ()> for Camera {
    fn event(
        camera: &mut Self,
        _: &Frame,
        event: frame::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            frame::Event::Buffer {
                format,
                width,
                height,
                stride,
            } => camera.wants = Some((format, width, height, stride)),
            frame::Event::Flags {
                flags: WEnum::Value(flags),
            } => camera.is_upside_down = flags.contains(frame::Flags::YInvert),
            frame::Event::Ready { .. } => camera.is_taken = Some(true),
            frame::Event::Failed => camera.is_taken = Some(false),
            _ => {}
        }
    }
}

fn shoot(wanted: Option<&str>, file: &Path) -> Result<(Shot, Transform), Problem> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Camera>(&conn)?;
    let qh = queue.handle();
    // The first version always offers a plain file to put the pixels in.
    let manager: Manager = globals.bind(&qh, 1..=1, ())?;
    let shm: WlShm = globals.bind(&qh, 1..=1, ())?;
    let mut camera = Camera::default();
    for global in globals.contents().clone_list() {
        if global.interface == WlOutput::interface().name {
            // Screens tell their name from version 4 on.
            let version = global.version.min(4);
            camera.screens.push(Screen {
                output: globals.registry().bind(global.name, version, &qh, ()),
                name: None,
                turned: Transform::Normal,
            });
        }
    }
    queue.roundtrip(&mut camera)?;

    let is_only_one = camera.screens.len() == 1;
    let screen = camera
        .screens
        .iter()
        .find(|screen| is_only_one || wanted.is_none() || screen.name.as_deref() == wanted)
        .ok_or("that screen is gone")?;
    let turned = screen.turned;
    let frame = manager.capture_output(0, &screen.output, &qh, ());
    while camera.wants.is_none() && camera.is_taken.is_none() {
        queue.blocking_dispatch(&mut camera)?;
    }
    let (format, width, height, row) = camera.wants.ok_or("the desktop gives no picture")?;
    let format = format.into_result()?;
    let kind = Kind::of(format).ok_or("the desktop uses colors I do not know")?;
    let bytes = row as usize * height as usize;
    if bytes == 0 || (row as usize) < width as usize * kind.bytes {
        return Err("the desktop offers a picture without a proper size".into());
    }

    let mut shared = nameless_file(file, bytes)?;
    let pool = shm.create_pool(shared.as_fd(), i32::try_from(bytes)?, &qh, ());
    let (wide, high) = (i32::try_from(width)?, i32::try_from(height)?);
    let buffer = pool.create_buffer(0, wide, high, i32::try_from(row)?, format, &qh, ());
    frame.copy(&buffer);
    while camera.is_taken.is_none() {
        queue.blocking_dispatch(&mut camera)?;
    }
    if camera.is_taken != Some(true) {
        return Err("the desktop could not take the picture".into());
    }
    let mut raw = Vec::with_capacity(bytes);
    shared.rewind()?;
    shared.read_to_end(&mut raw)?;
    let shot = Shot {
        raw,
        kind,
        row: row as usize,
        size: (width as usize, height as usize),
        is_upside_down: camera.is_upside_down,
    };
    Ok((shot, turned))
}

/// Room for the pixels, which is gone when it is closed.
fn nameless_file(file: &Path, bytes: usize) -> std::io::Result<File> {
    let _ = std::fs::remove_file(file);
    let shared = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(file)?;
    std::fs::remove_file(file)?;
    shared.set_len(bytes as u64)?;
    Ok(shared)
}

/// How one pixel is written: its bytes, where red, green and blue begin in it, and the bits of each.
#[derive(Clone, Copy)]
struct Kind {
    bytes: usize,
    starts: [u32; 3],
    bits: u32,
}

impl Kind {
    fn of(format: Format) -> Option<Self> {
        let (bytes, starts, bits) = match format {
            Format::Xrgb8888 | Format::Argb8888 => (4, [16, 8, 0], 8),
            Format::Xbgr8888 | Format::Abgr8888 => (4, [0, 8, 16], 8),
            Format::Rgbx8888 | Format::Rgba8888 => (4, [24, 16, 8], 8),
            Format::Bgrx8888 | Format::Bgra8888 => (4, [8, 16, 24], 8),
            Format::Xrgb2101010 | Format::Argb2101010 => (4, [20, 10, 0], 10),
            Format::Xbgr2101010 | Format::Abgr2101010 => (4, [0, 10, 20], 10),
            Format::Rgb888 => (3, [16, 8, 0], 8),
            Format::Bgr888 => (3, [0, 8, 16], 8),
            _ => return None,
        };
        Some(Self {
            bytes,
            starts,
            bits,
        })
    }

    fn color(self, pixel: &[u8]) -> [u8; 3] {
        let whole = pixel
            .iter()
            .rev()
            .fold(0, |whole, byte| whole << 8 | u32::from(*byte));
        self.starts
            .map(|start| (whole >> (start + self.bits - 8)) as u8)
    }
}

/// The pixels the way the desktop gave them.
struct Shot {
    raw: Vec<u8>,
    kind: Kind,
    row: usize,
    size: (usize, usize),
    is_upside_down: bool,
}

struct Upright {
    colors: Vec<[u8; 3]>,
    width: usize,
}

impl Shot {
    /// The pixels the way the user sees them, on a screen that is turned like this.
    fn upright(&self, turned: Transform) -> Upright {
        let (wide, high) = self.size;
        let is_sideways = matches!(
            turned,
            Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270
        );
        let (width, height) = if is_sideways {
            (high, wide)
        } else {
            (wide, high)
        };
        let (right, low) = (width - 1, height - 1);
        let mut colors = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let (from_x, from_y) = match turned {
                    Transform::_90 => (y, right - x),
                    Transform::_180 => (right - x, low - y),
                    Transform::_270 => (low - y, x),
                    Transform::Flipped => (right - x, y),
                    Transform::Flipped90 => (y, x),
                    Transform::Flipped180 => (x, low - y),
                    Transform::Flipped270 => (low - y, right - x),
                    _ => (x, y),
                };
                let from_y = if self.is_upside_down {
                    high - 1 - from_y
                } else {
                    from_y
                };
                let at = from_y * self.row + from_x * self.kind.bytes;
                colors.push(self.kind.color(&self.raw[at..at + self.kind.bytes]));
            }
        }
        Upright { colors, width }
    }
}

/// Each new pixel is the average of all it covers, so that small text stays readable.
fn shrink(from: &Upright, (width, height): (u32, u32)) -> Vec<u8> {
    let (width, height) = (width as usize, height as usize);
    let across = covered(from.width, width);
    let down = covered(from.colors.len() / from.width, height);
    let mut pixels = Vec::with_capacity(width * height * 4);
    let mut sums = vec![[0.0f32; 3]; width];
    for rows in &down {
        sums.fill([0.0; 3]);
        for (y, tall) in rows {
            let row = &from.colors[y * from.width..][..from.width];
            for (sum, columns) in sums.iter_mut().zip(&across) {
                for (x, wide) in columns {
                    for (sum, color) in sum.iter_mut().zip(row[*x]) {
                        *sum += f32::from(color) * wide * tall;
                    }
                }
            }
        }
        for [red, green, blue] in &sums {
            pixels.extend([red, green, blue].map(|sum| sum.round() as u8));
            pixels.push(255);
        }
    }
    pixels
}

/// For each of the new pixels in a row, the old ones it covers and how much each counts.
fn covered(old: usize, new: usize) -> Vec<Vec<(usize, f32)>> {
    let step = old as f64 / new as f64;
    (0..new)
        .map(|at| {
            let (start, end) = (at as f64 * step, (at + 1) as f64 * step);
            (start as usize..(end.ceil() as usize).min(old))
                .map(|pixel| {
                    let part = end.min((pixel + 1) as f64) - start.max(pixel as f64);
                    (pixel, (part / step) as f32)
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Red, green and blue above white, black and grey.
    const COLORS: [[u8; 3]; 6] = [
        [255, 0, 0],
        [0, 255, 0],
        [0, 0, 255],
        [255, 255, 255],
        [0, 0, 0],
        [128, 128, 128],
    ];

    fn shot() -> Shot {
        let pixel = |[red, green, blue]: [u8; 3]| [blue, green, red, 0];
        Shot {
            // Each row ends with four bytes that mean nothing.
            raw: COLORS
                .chunks(3)
                .flat_map(|row| [row.iter().copied().flat_map(pixel).collect(), vec![9; 4]])
                .flatten()
                .collect(),
            kind: Kind::of(Format::Xrgb8888).unwrap(),
            row: 16,
            size: (3, 2),
            is_upside_down: false,
        }
    }

    fn places(upright: &Upright) -> (usize, Vec<usize>) {
        let place = |color| COLORS.iter().position(|known| known == color).unwrap();
        (upright.width, upright.colors.iter().map(place).collect())
    }

    #[test]
    fn turned_screens_come_out_upright() {
        let mut shot = shot();
        for (turned, expected) in [
            (Transform::Normal, (3, vec![0, 1, 2, 3, 4, 5])),
            (Transform::_90, (2, vec![3, 0, 4, 1, 5, 2])),
            (Transform::_180, (3, vec![5, 4, 3, 2, 1, 0])),
            (Transform::_270, (2, vec![2, 5, 1, 4, 0, 3])),
            (Transform::Flipped, (3, vec![2, 1, 0, 5, 4, 3])),
            (Transform::Flipped90, (2, vec![0, 3, 1, 4, 2, 5])),
            (Transform::Flipped180, (3, vec![3, 4, 5, 0, 1, 2])),
            (Transform::Flipped270, (2, vec![5, 2, 4, 1, 3, 0])),
        ] {
            assert_eq!(places(&shot.upright(turned)), expected, "{turned:?}");
        }
        shot.is_upside_down = true;
        let expected = (3, vec![3, 4, 5, 0, 1, 2]);
        assert_eq!(places(&shot.upright(Transform::Normal)), expected);
    }

    #[test]
    fn knows_how_colors_are_written() {
        let color = |format, pixel: &[u8]| Kind::of(format).unwrap().color(pixel);
        assert_eq!(color(Format::Xrgb8888, &[3, 2, 1, 0]), [1, 2, 3]);
        assert_eq!(color(Format::Abgr8888, &[1, 2, 3, 255]), [1, 2, 3]);
        assert_eq!(color(Format::Bgr888, &[1, 2, 3]), [1, 2, 3]);
        let ten_bits = (1023u32 << 20 | 512 << 10).to_le_bytes();
        assert_eq!(color(Format::Xrgb2101010, &ten_bits), [255, 128, 0]);
    }

    /// Takes a picture of the real screen: `SCREEN=/tmp/screen.png SIZE=1280x720 NAME=HEADLESS-1
    /// cargo test --release try_screen -- --ignored --nocapture`. The name can be left out.
    #[test]
    #[ignore]
    fn try_screen() {
        let size = std::env::var("SIZE").unwrap();
        let (width, height) = size.split_once('x').unwrap();
        let size = (width.parse().unwrap(), height.parse().unwrap());
        let name = std::env::var("NAME").ok();
        let file = std::env::var("SCREEN").unwrap();
        let started = std::time::Instant::now();
        take(name.as_deref(), size, Path::new(&file)).unwrap();
        println!("It took {:?}.", started.elapsed());
    }

    #[test]
    fn a_smaller_picture_keeps_the_average() {
        let from = Upright {
            colors: [[0; 3], [100; 3], [200; 3]].repeat(2),
            width: 3,
        };
        let pixels = shrink(&from, (2, 1));
        assert_eq!(pixels, [33, 33, 33, 255, 167, 167, 167, 255]);
        let same = shrink(&from, (3, 2));
        let reds: Vec<u8> = same.iter().step_by(4).copied().collect();
        assert_eq!(reds, [0, 100, 200, 0, 100, 200]);
    }
}
