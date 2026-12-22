/// A Bethesda game profile used to choose texture optimization defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Game {
    Tes3,
    Tes4,
    Fnv,
    Sle,
    Sse,
    Fo4,
    Starfield,
    Custom,
}

impl Game {
    #[must_use]
    pub const fn uses_modern_texture_formats(self) -> bool {
        matches!(self, Self::Sse | Self::Fo4 | Self::Starfield)
    }
}
