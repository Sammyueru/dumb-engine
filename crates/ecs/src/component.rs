//! Component metadata. Components are plain old data with a reflected field table, which is what
//! lets the inspector, scene files, circuits and Swift all work on them without per-type code.

use std::{alloc::Layout, fmt};

/// A handle to an entity. Stale handles are detected through the generation.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Entity {
    pub index: u32,
    pub generation: u32,
}

impl Entity {
    pub const NONE: Entity = Entity { index: u32::MAX, generation: 0 };
    pub fn is_none(self) -> bool {
        self.index == u32::MAX
    }
    pub fn to_bits(self) -> u64 {
        (self.generation as u64) << 32 | self.index as u64
    }
    pub fn from_bits(b: u64) -> Self {
        Entity { index: b as u32, generation: (b >> 32) as u32 }
    }
}
impl Default for Entity {
    fn default() -> Self {
        Self::NONE
    }
}
impl fmt::Debug for Entity {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.is_none() { write!(f, "none") } else { write!(f, "{}v{}", self.index, self.generation) }
    }
}

/// An interned string. Resolve it with [`crate::World::str`].
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Str(pub u32);
impl Str {
    pub const EMPTY: Str = Str(0);
}

/// A project-relative asset path (or a `builtin:` name), interned.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Asset(pub Str);

/// Linear RGBA.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Color(pub [f32; 4]);
impl Default for Color {
    fn default() -> Self {
        Self::WHITE
    }
}
impl Color {
    pub const WHITE: Color = Color([1.0; 4]);
    pub const BLACK: Color = Color([0.0, 0.0, 0.0, 1.0]);
    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Color([r, g, b, 1.0])
    }
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Color([r, g, b, a])
    }
    /// From the usual notation, such as `Color::hex(0x3D9BFF)`.
    pub fn hex(v: u32) -> Self {
        let linear = |shift: u32| {
            let c = (v >> shift & 255) as f32 / 255.0;
            if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        Color::rgb(linear(16), linear(8), linear(0))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FieldKind {
    F32,
    I32,
    U32,
    Bool,
    Vec2,
    Vec3,
    Vec4,
    Quat,
    /// Linear RGBA, four floats.
    Color,
    Str,
    Asset,
    Entity,
    /// A `u32` index into these names.
    Enum(&'static [&'static str]),
}

impl FieldKind {
    pub const fn size(self) -> usize {
        match self {
            FieldKind::Bool => 1,
            FieldKind::Vec2 | FieldKind::Entity => 8,
            FieldKind::Vec3 => 12,
            FieldKind::Vec4 | FieldKind::Quat | FieldKind::Color => 16,
            _ => 4,
        }
    }
    pub const fn align(self) -> usize {
        if matches!(self, FieldKind::Bool) { 1 } else { 4 }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FieldInfo {
    pub name: &'static str,
    pub kind: FieldKind,
    pub offset: usize,
}

/// Everything the engine knows about a component type.
#[derive(Clone, Debug)]
pub struct ComponentInfo {
    /// `Name`, or `namespace::Name`.
    pub name: &'static str,
    /// The Rust module that defines it; empty for other languages.
    pub module: &'static str,
    pub layout: Layout,
    pub fields: &'static [FieldInfo],
    pub default: Box<[u8]>,
    /// Runtime-only: hidden from the inspector and never written to scenes.
    pub transient: bool,
}

impl ComponentInfo {
    /// The name split into its namespace (which may be empty) and the rest.
    pub fn split_name(&self) -> (&'static str, &'static str) {
        self.name.rsplit_once("::").unwrap_or(("", self.name))
    }
    pub fn field(&self, name: &str) -> Option<&FieldInfo> {
        self.fields.iter().find(|f| f.name == name)
    }
    pub(crate) fn same_shape(&self, o: &Self) -> bool {
        self.layout == o.layout && self.fields == o.fields
    }
}

/// A type usable as a component field.
///
/// # Safety
/// `KIND` must describe the exact layout, and any bit pattern the engine writes for that kind
/// must be valid.
pub unsafe trait Field: Copy {
    const KIND: FieldKind;
}
macro_rules! fields { ($($t:ty => $k:ident),*) => { $(unsafe impl Field for $t { const KIND: FieldKind = FieldKind::$k; })* } }
fields!(f32 => F32, i32 => I32, u32 => U32, bool => Bool, Str => Str, Asset => Asset, Entity => Entity,
        glam::Vec2 => Vec2, glam::Vec3 => Vec3, glam::Vec4 => Vec4, glam::Quat => Quat, Color => Color);

/// A component. Implement it with [`crate::component!`].
///
/// # Safety
/// `FIELDS` offsets and kinds must match the `repr(C)` layout of `Self`, and `NAME` must be unique:
/// it is the identity shared between Rust, Swift and circuits.
pub unsafe trait Component: Copy + Default + Send + Sync + 'static {
    const NAME: &'static str;
    const MODULE: &'static str = "";
    const FIELDS: &'static [FieldInfo];
    const TRANSIENT: bool = false;
    const HASH: u64 = hash_name(Self::NAME);

    fn info() -> ComponentInfo {
        let v = Self::default();
        let size = size_of::<Self>();
        let mut default = vec![0u8; size].into_boxed_slice();
        // SAFETY: Self is Copy; both regions are `size` bytes. Padding bytes, if any, are only
        // ever copied around, never interpreted.
        unsafe { std::ptr::copy_nonoverlapping(&v as *const Self as *const u8, default.as_mut_ptr(), size) };
        ComponentInfo {
            name: Self::NAME,
            module: Self::MODULE,
            layout: Layout::new::<Self>(),
            fields: Self::FIELDS,
            default,
            transient: Self::TRANSIENT,
        }
    }
}

/// Whether a component name can be written in scene files and circuits: words joined by `::`.
pub fn valid_name(s: &str) -> bool {
    s.split("::").all(|p| p.starts_with(|c: char| c.is_alphabetic() || c == '_') && p.chars().all(|c| c.is_alphanumeric() || c == '_'))
}

/// FNV-1a. Component identity is a name hash so it is stable across dynamic libraries.
pub const fn hash_name(s: &str) -> u64 {
    let b = s.as_bytes();
    let mut h = 0xcbf29ce484222325u64;
    let mut i = 0;
    while i < b.len() {
        h = (h ^ b[i] as u64).wrapping_mul(0x100000001b3);
        i += 1;
    }
    h
}

/// Defines a component: a `repr(C)` struct with defaults and reflection.
///
/// ```
/// use dumb_ecs::Component;
///
/// dumb_ecs::component! {
///     /// Units per second.
///     pub struct Speed { pub value: f32 = 5.0, pub boost: bool = false }
///
///     namespace combat;
///     pub struct Armor { pub value: f32 = 1.0 }
/// }
/// assert_eq!(Armor::NAME, "combat::Armor");
/// ```
/// Prefix the struct with `transient` for runtime-only data that must not be saved. `namespace a::b;`
/// applies to the components after it, so that libraries can use the same names without clashing.
#[macro_export]
macro_rules! component {
    (@in [$($ns:ident)*]) => {};
    (@in [$($old:ident)*] namespace $($ns:ident)::+; $($rest:tt)*) => { $crate::component!(@in [$($ns)+] $($rest)*); };
    (@in [$($ns:ident)*] $(#[$m:meta])* $v:vis struct $n:ident { $($(#[$fm:meta])* $fv:vis $f:ident : $t:ty = $d:expr),* $(,)? } $($rest:tt)*) => {
        $crate::component!(@one [$($ns)*] false, $(#[$m])* $v struct $n { $($(#[$fm])* $fv $f : $t = $d),* });
        $crate::component!(@in [$($ns)*] $($rest)*);
    };
    (@in [$($ns:ident)*] $(#[$m:meta])* transient $v:vis struct $n:ident { $($(#[$fm:meta])* $fv:vis $f:ident : $t:ty = $d:expr),* $(,)? } $($rest:tt)*) => {
        $crate::component!(@one [$($ns)*] true, $(#[$m])* $v struct $n { $($(#[$fm])* $fv $f : $t = $d),* });
        $crate::component!(@in [$($ns)*] $($rest)*);
    };
    (@one [$($ns:ident)*] $tr:literal, $(#[$m:meta])* $v:vis struct $n:ident { $($(#[$fm:meta])* $fv:vis $f:ident : $t:ty = $d:expr),* }) => {
        $(#[$m])*
        #[repr(C)]
        #[derive(Clone, Copy, Debug, PartialEq)]
        $v struct $n { $($(#[$fm])* $fv $f : $t),* }
        impl Default for $n { fn default() -> Self { Self { $($f: $d),* } } }
        // SAFETY: repr(C), offsets come from offset_of!, kinds from the field types themselves.
        unsafe impl $crate::Component for $n {
            const NAME: &'static str = concat!($(stringify!($ns), "::",)* stringify!($n));
            const MODULE: &'static str = module_path!();
            const TRANSIENT: bool = $tr;
            const FIELDS: &'static [$crate::FieldInfo] = &[$($crate::FieldInfo {
                name: stringify!($f),
                kind: <$t as $crate::Field>::KIND,
                offset: ::std::mem::offset_of!($n, $f),
            }),*];
        }
    };
    ($($all:tt)*) => { $crate::component!(@in [] $($all)*); };
}

/// Defines a `u32`-backed enum usable as a component field. Unlike a Rust enum, any bit pattern is
/// valid, so data coming from files or other languages can never cause undefined behaviour.
#[macro_export]
macro_rules! field_enum {
    ($(#[$m:meta])* $v:vis enum $n:ident { $($k:ident),* $(,)? }) => {
        $(#[$m])*
        #[repr(transparent)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
        $v struct $n(pub u32);
        $crate::field_enum!(@consts $n, 0u32, $($k),*);
        // SAFETY: transparent over u32.
        unsafe impl $crate::Field for $n {
            const KIND: $crate::FieldKind = $crate::FieldKind::Enum(&[$(stringify!($k)),*]);
        }
    };
    (@consts $n:ident, $i:expr, $k:ident $(, $r:ident)*) => {
        #[allow(non_upper_case_globals)]
        impl $n { pub const $k: $n = $n($i); }
        $crate::field_enum!(@consts $n, $i + 1, $($r),*);
    };
    (@consts $n:ident, $i:expr,) => {};
}
