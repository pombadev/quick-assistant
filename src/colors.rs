//! The colours of the box, dark or light.
use cosmic_text::Color;

type Fill = [u8; 4];

#[derive(Debug, PartialEq)]
pub struct Colors {
    pub background: Fill,
    pub edge: Color,
    pub field: Fill,
    pub code_box: Fill,
    pub button: Fill,
    pub button_hover: Fill,
    pub bubble: Fill,
    pub own_bubble: Fill,
    pub option: Fill,
    pub lit_option: Fill,
    /// What is chosen or switched on, and what is written on that.
    pub lit: Fill,
    pub on_lit: Color,
    pub quiet_line: Fill,
    pub switched_off: Fill,
    pub knob_off: Fill,
    pub main_button: Fill,
    pub main_button_hover: Fill,
    pub on_main: Color,
    pub on_main_dim: Color,
    pub text: Color,
    pub dim: Color,
    pub off: Color,
    pub warning: Color,
    pub removed: Color,
    pub added: Color,
    pub caret: Color,
    /// Always stands for the user: the microphone is open for them.
    pub voice: Color,
    pub voice_hover: Fill,
    pub voice_field: Fill,
    pub on_voice: Color,
    pub selected: Color,
}

pub static DARK: Colors = Colors {
    background: [21, 19, 26, 246],
    edge: Color::rgba(226, 218, 240, 92),
    field: [36, 33, 43, 255],
    code_box: [7, 6, 10, 255],
    button: [48, 44, 56, 255],
    button_hover: [66, 61, 77, 255],
    bubble: [36, 33, 43, 255],
    own_bubble: [70, 62, 96, 255],
    option: [34, 31, 41, 255],
    lit_option: [53, 48, 64, 255],
    lit: [120, 215, 255, 255],
    on_lit: Color::rgb(23, 20, 29),
    quiet_line: [119, 112, 127, 255],
    switched_off: [119, 112, 127, 255],
    knob_off: [242, 239, 245, 255],
    main_button: [242, 239, 245, 255],
    main_button_hover: [255, 255, 255, 255],
    on_main: Color::rgb(23, 20, 29),
    on_main_dim: Color::rgb(103, 98, 112),
    text: Color::rgb(242, 239, 245),
    dim: Color::rgb(168, 161, 178),
    off: Color::rgb(127, 120, 136),
    warning: Color::rgb(255, 200, 110),
    removed: Color::rgb(255, 157, 145),
    added: Color::rgb(143, 224, 168),
    caret: Color::rgb(120, 215, 255),
    voice: Color::rgb(185, 166, 245),
    voice_hover: [205, 190, 250, 255],
    voice_field: [47, 41, 68, 255],
    on_voice: Color::rgb(23, 20, 29),
    selected: Color::rgb(66, 84, 122),
};

pub static LIGHT: Colors = Colors {
    background: [251, 250, 245, 250],
    edge: Color::rgba(40, 34, 52, 110),
    field: [238, 235, 228, 255],
    code_box: [240, 237, 230, 255],
    button: [228, 224, 216, 255],
    button_hover: [214, 209, 199, 255],
    bubble: [238, 235, 228, 255],
    own_bubble: [224, 215, 248, 255],
    option: [241, 238, 231, 255],
    lit_option: [225, 240, 249, 255],
    lit: [20, 112, 164, 255],
    on_lit: Color::rgb(255, 255, 255),
    quiet_line: [146, 140, 152, 255],
    switched_off: [146, 140, 152, 255],
    knob_off: [255, 255, 255, 255],
    main_button: [38, 34, 46, 255],
    main_button_hover: [62, 57, 73, 255],
    on_main: Color::rgb(250, 249, 245),
    on_main_dim: Color::rgb(184, 178, 192),
    text: Color::rgb(21, 23, 28),
    dim: Color::rgb(95, 90, 105),
    off: Color::rgb(138, 132, 145),
    warning: Color::rgb(150, 86, 0),
    removed: Color::rgb(176, 44, 32),
    added: Color::rgb(18, 112, 56),
    caret: Color::rgb(20, 112, 164),
    voice: Color::rgb(104, 74, 190),
    voice_hover: [124, 94, 208, 255],
    voice_field: [236, 230, 251, 255],
    on_voice: Color::rgb(255, 255, 255),
    selected: Color::rgb(176, 214, 240),
};

/// What the user chose.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Theme {
    Dark,
    Light,
    /// The same as the rest of the desktop.
    #[default]
    System,
}

impl Theme {
    pub const ALL: [Self; 3] = [Self::Dark, Self::Light, Self::System];

    pub fn name(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::System => "System",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|theme| theme.name() == name)
    }

    pub fn colors(self, desktop_is_light: bool) -> &'static Colors {
        match self {
            Self::Light => &LIGHT,
            Self::System if desktop_is_light => &LIGHT,
            _ => &DARK,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How well one colour can be read on another, from 1 to 21.
    fn contrast(ink: Color, paper: Fill) -> f32 {
        let brightness = |color: [u8; 4]| {
            let parts = [(color[0], 0.2126), (color[1], 0.7152), (color[2], 0.0722)];
            parts
                .map(|(part, weight)| (f32::from(part) / 255.0).powf(2.2) * weight)
                .iter()
                .sum::<f32>()
        };
        let (one, other) = (brightness(ink.as_rgba()), brightness(paper));
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }

    #[test]
    fn everything_can_be_read() {
        for c in [&DARK, &LIGHT] {
            let papers = [
                c.background,
                c.field,
                c.button,
                c.bubble,
                c.code_box,
                c.option,
            ];
            for paper in papers {
                for ink in [c.text, c.dim] {
                    assert!(contrast(ink, paper) >= 4.5, "{ink:?} on {paper:?}");
                }
            }
            for (ink, paper) in [
                (c.text, c.own_bubble),
                (c.text, c.button_hover),
                (c.text, c.lit_option),
                (c.text, c.selected.as_rgba()),
                (c.on_lit, c.lit),
                (c.on_main, c.main_button),
                (c.on_main, c.main_button_hover),
                (c.warning, c.background),
                (c.caret, c.background),
                (c.caret, c.bubble),
                (c.text, c.voice_field),
                (c.voice, c.voice_field),
                (c.on_voice, c.voice.as_rgba()),
                (c.on_voice, c.voice_hover),
                (c.added, c.background),
                (c.added, c.code_box),
                (c.removed, c.code_box),
            ] {
                assert!(contrast(ink, paper) >= 4.5, "{ink:?} on {paper:?}");
            }
        }
    }

    #[test]
    fn follows_the_desktop_only_when_asked_to() {
        assert_eq!(Theme::System.colors(true), &LIGHT);
        assert_eq!(Theme::System.colors(false), &DARK);
        assert_eq!(Theme::Dark.colors(true), &DARK);
        assert_eq!(Theme::Light.colors(false), &LIGHT);
    }
}
