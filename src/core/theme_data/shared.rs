//! Sharing identical element data across the themes of a loading pass
//! (hash-consing), and identical storyboards and bindings.
//!
//! Every system loads its own [`ThemeData`](super::ThemeData) from the same
//! theme set, so most elements come out identical from one system to the
//! next: RetroPie carbon's `carbon.xml` defines the same views for every
//! system, and a Batocera theme (one root file for every system) only
//! differs where `${system.*}` variables or subsets are substituted. ES
//! keeps one copy per system (about 1 KB per element: ES's six-slot
//! `Property` per property).
//!
//! An element's properties are built in place while its theme is parsed
//! ([`PropertyList::Owned`]); at the end of the theme's load they are
//! frozen into an exact-size shared slice ([`PropertyList::Shared`]). During
//! a theme loading pass (a [`FileCacheScope`](super::FileCacheScope) alive),
//! a frozen list equal, bit for bit, to one an earlier theme of the pass
//! froze is replaced by that one ([`Interner`]). Only lists that are
//! identical after every substitution are shared, so each element answers
//! exactly what its own copy answered. A shared list modified later (a
//! per-game theme file appended to a copy of the theme) is copied first.
//! Without a pass, the identical lists of the theme itself are shared
//! (custom views copy their ancestors' elements).
//!
//! Storyboards and bindings are `Arc`s that the components keep (immutable
//! data: a component's running state is in its own animator). Identical
//! ones share one `Arc` ([`Dedup`]): across the themes of a loading pass
//! (the threaded loading's workers load the systems of one pass), else
//! within the theme. Batocera's carbon defines a storyboard per element and
//! event (764 per system), but only 42 different ones, the same for every
//! system.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use super::binding::Binding;
use super::storyboard::{Animation, AnimationValue, Storyboard};
use super::{Property, ThemeElement};

/// A property and its name.
type Entry = (&'static str, Property);

/// A frozen property list.
type SharedList = Arc<[Entry]>;

/// An element's properties, in insertion order.
#[derive(Debug, Clone)]
pub(super) enum PropertyList {
    /// Being built (a theme being parsed, or a shared list being modified).
    Owned(Vec<Entry>),
    /// Frozen at the end of a load: exact size, possibly shared with other
    /// elements and themes.
    Shared(SharedList),
}

impl Default for PropertyList {
    fn default() -> Self {
        PropertyList::Owned(Vec::new())
    }
}

impl PartialEq for PropertyList {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl PropertyList {
    pub(super) fn as_slice(&self) -> &[Entry] {
        match self {
            PropertyList::Owned(v) => v,
            PropertyList::Shared(s) => s,
        }
    }

    /// The list to modify: a shared list is copied first (copy on write).
    pub(super) fn to_mut(&mut self) -> &mut Vec<Entry> {
        if let PropertyList::Shared(s) = self {
            *self = PropertyList::Owned(s.to_vec());
        }
        match self {
            PropertyList::Owned(v) => v,
            PropertyList::Shared(_) => unreachable!("copied above"),
        }
    }

    /// Freezes the list: the interner's copy of an identical list when
    /// there is one, else an exact-size slice registered with the interner.
    pub(super) fn freeze(&mut self, interner: &mut Interner) {
        let PropertyList::Owned(v) = self else {
            return;
        };
        *self = PropertyList::Shared(interner.intern(std::mem::take(v)));
    }
}

/// `a` and `b` hold the same bits: same names, same values in every slot
/// (floats compared by their bits: `-0.0` and `0.0` are not merged, a NaN
/// matches itself).
fn same_bits(a: &[Entry], b: &[Entry]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|((na, pa), (nb, pb))| {
            na == nb
                && pa.r.x.to_bits() == pb.r.x.to_bits()
                && pa.r.y.to_bits() == pb.r.y.to_bits()
                && pa.r.z.to_bits() == pb.r.z.to_bits()
                && pa.r.w.to_bits() == pb.r.w.to_bits()
                && pa.v.x.to_bits() == pb.v.x.to_bits()
                && pa.v.y.to_bits() == pb.v.y.to_bits()
                && pa.f.to_bits() == pb.f.to_bits()
                && pa.i == pb.i
                && pa.b == pb.b
                && pa.s == pb.s
        })
}

/// The FxHash function (rustc's): a multiply and a rotation per word.
/// The tables here live for one loading pass and hash data read from theme
/// files: no need for SipHash's protection, which cost 4 times more.
#[derive(Default)]
struct FxHasher(u64);

impl FxHasher {
    #[inline]
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            self.add(u64::from_le_bytes(chunk.try_into().unwrap_or_default()));
        }
        let mut last = [0u8; 8];
        let rest = chunks.remainder();
        last[..rest.len()].copy_from_slice(rest);
        self.add(u64::from_le_bytes(last));
    }

    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.add(u64::from(i));
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.add(u64::from(i));
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }

    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}

/// The hash of a list, consistent with [`same_bits`].
fn hash_bits(props: &[Entry]) -> u64 {
    let mut h = FxHasher::default();
    props.len().hash(&mut h);
    for (name, p) in props {
        name.hash(&mut h);
        for x in [p.r.x, p.r.y, p.r.z, p.r.w, p.v.x, p.v.y, p.f] {
            x.to_bits().hash(&mut h);
        }
        p.i.hash(&mut h);
        p.b.hash(&mut h);
        p.s.hash(&mut h);
    }
    h.finish()
}

/// The frozen property lists of a theme loading pass (or of one theme
/// loaded outside a pass), by content. Lives in the pass (freed with its
/// last scope); the lists themselves live as long as a theme uses them.
#[derive(Default)]
pub(super) struct Interner {
    lists: HashMap<u64, Vec<SharedList>>,
}

impl Interner {
    /// The pass's list identical to `props`, or `props` frozen and
    /// registered.
    fn intern(&mut self, props: Vec<Entry>) -> SharedList {
        let bucket = self.lists.entry(hash_bits(&props)).or_default();
        if let Some(known) = bucket.iter().find(|known| same_bits(known, &props)) {
            return known.clone();
        }
        let list: SharedList = props.into();
        bucket.push(list.clone());
        list
    }

    /// The number of distinct lists (tests).
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.lists.values().map(Vec::len).sum()
    }
}

/// `a` and `b` hold the same bits (see [`same_bits`]).
fn same_value(a: &AnimationValue, b: &AnimationValue) -> bool {
    use AnimationValue as V;
    match (a, b) {
        (V::Float(a), V::Float(b)) => a.to_bits() == b.to_bits(),
        (V::Color(a), V::Color(b)) => a == b,
        (V::Pair(a), V::Pair(b)) => {
            a.x.to_bits() == b.x.to_bits() && a.y.to_bits() == b.y.to_bits()
        }
        (V::Rect(a), V::Rect(b)) => {
            a.x.to_bits() == b.x.to_bits()
                && a.y.to_bits() == b.y.to_bits()
                && a.z.to_bits() == b.z.to_bits()
                && a.w.to_bits() == b.w.to_bits()
        }
        (V::Str(a), V::Str(b)) => a == b,
        (V::Bool(a), V::Bool(b)) => a == b,
        _ => false,
    }
}

/// Bindings with the same content (a binding is compiled from its source
/// text: same source, same expression).
fn same_binding(a: &Arc<Binding>, b: &Arc<Binding>) -> bool {
    Arc::ptr_eq(a, b) || **a == **b
}

/// `a` and `b` are the same animation, bit for bit.
fn same_animation(a: &Animation, b: &Animation) -> bool {
    let same_opt = |a: &Option<AnimationValue>, b: &Option<AnimationValue>| match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => same_value(a, b),
        _ => false,
    };
    a.property == b.property
        && a.kind == b.kind
        && same_opt(&a.from, &b.from)
        && same_opt(&a.to, &b.to)
        && a.begin == b.begin
        && a.duration == b.duration
        && a.repeat == b.repeat
        && a.auto_reverse == b.auto_reverse
        && a.easing == b.easing
        && a.enabled == b.enabled
        && match (&a.enabled_binding, &b.enabled_binding) {
            (None, None) => true,
            (Some(a), Some(b)) => same_binding(a, b),
            _ => false,
        }
}

/// `a` and `b` are the same storyboard, bit for bit.
fn same_storyboard(a: &Storyboard, b: &Storyboard) -> bool {
    a.event == b.event
        && a.repeat == b.repeat
        && a.repeat_at == b.repeat_at
        && a.animations.len() == b.animations.len()
        && a.animations
            .iter()
            .zip(&b.animations)
            .all(|(a, b)| same_animation(a, b))
}

/// A hash of a storyboard consistent with [`same_storyboard`] (a subset of
/// its fields).
fn hash_storyboard(sb: &Storyboard) -> u64 {
    let mut h = FxHasher::default();
    sb.event.hash(&mut h);
    sb.repeat.hash(&mut h);
    sb.animations.len().hash(&mut h);
    for a in &sb.animations {
        a.property.hash(&mut h);
        a.begin.hash(&mut h);
        a.duration.hash(&mut h);
    }
    h.finish()
}

/// The hash of a binding, consistent with [`same_binding`] (equal bindings
/// have the same source text).
fn hash_binding(binding: &Binding) -> u64 {
    let mut h = FxHasher::default();
    binding.source().hash(&mut h);
    h.finish()
}

/// The storyboards and bindings of a theme loading pass (or of one theme
/// loaded outside a pass), by content: an identical one met again is
/// replaced by the first one's `Arc`. Lives in the pass (freed with its
/// last scope); the storyboards and bindings live as long as a theme or a
/// component uses them.
#[derive(Default)]
pub(super) struct Dedup {
    storyboards: HashMap<u64, Vec<Arc<Storyboard>>>,
    bindings: HashMap<u64, Vec<Arc<Binding>>>,
}

impl Dedup {
    fn storyboard(&mut self, sb: &mut Arc<Storyboard>) {
        let bucket = self.storyboards.entry(hash_storyboard(sb)).or_default();
        match bucket.iter().find(|known| same_storyboard(known, sb)) {
            Some(known) => *sb = known.clone(),
            None => bucket.push(sb.clone()),
        }
    }

    fn binding(&mut self, binding: &mut Arc<Binding>) {
        let bucket = self.bindings.entry(hash_binding(binding)).or_default();
        match bucket.iter().find(|known| same_binding(known, binding)) {
            Some(known) => *binding = known.clone(),
            None => bucket.push(binding.clone()),
        }
    }

    /// Shares this element's storyboards and bindings with the identical
    /// ones met before.
    pub(super) fn share(&mut self, element: &mut ThemeElement) {
        if let Some(ext) = element.ext.as_deref_mut() {
            for sb in &mut ext.storyboards {
                self.storyboard(sb);
            }
            for (_, binding) in &mut ext.bindings {
                self.binding(binding);
            }
        }
    }
}

impl ThemeElement {
    /// Calls `f` on this element and its children, recursively.
    pub(super) fn for_each_mut(&mut self, f: &mut dyn FnMut(&mut ThemeElement)) {
        f(self);
        if let Some(ext) = self.ext.as_deref_mut() {
            for (_, child) in &mut ext.children {
                child.for_each_mut(f);
            }
        }
    }

    /// Whether this element's properties are the same shared list as
    /// `other`'s (tests).
    #[cfg(test)]
    pub(super) fn shares_properties(&self, other: &ThemeElement) -> bool {
        match (&self.properties, &other.properties) {
            (PropertyList::Shared(a), PropertyList::Shared(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::math::{Vec2, Vec4};

    fn prop(f: f32, s: &str) -> Property {
        Property {
            r: Vec4::new(f, 0.0, 0.0, 0.0),
            v: Vec2::new(f, 0.0),
            s: s.to_owned(),
            i: 0,
            f,
            b: false,
        }
    }

    fn list(f: f32, s: &str) -> Vec<Entry> {
        vec![("pos", prop(f, s)), ("text", prop(0.0, "x"))]
    }

    #[test]
    fn identical_lists_are_shared() {
        let mut interner = Interner::default();
        let a = interner.intern(list(0.5, "a"));
        let b = interner.intern(list(0.5, "a"));
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(interner.len(), 1);
    }

    #[test]
    fn different_lists_are_not_shared() {
        let mut interner = Interner::default();
        let base = interner.intern(list(0.5, "a"));
        let mut lists = vec![
            list(0.25, "a"),
            list(0.5, "b"),
            list(-0.0, "a"),
            vec![("pos", prop(0.5, "a"))],
            vec![("size", prop(0.5, "a")), ("text", prop(0.0, "x"))],
        ];
        // every slot counts
        for edit in [
            |p: &mut Property| p.r.w = 1.0,
            |p: &mut Property| p.v.y = 1.0,
            |p: &mut Property| p.i = 1,
            |p: &mut Property| p.b = true,
        ] {
            let mut l = list(0.5, "a");
            edit(&mut l[0].1);
            lists.push(l);
        }
        for l in lists {
            let other = interner.intern(l.clone());
            assert!(!Arc::ptr_eq(&base, &other), "{l:?}");
            assert_eq!(&*other, l.as_slice());
        }
        // 0.0 and -0.0 are equal floats but not merged
        let zero = interner.intern(list(0.0, "a"));
        let negative_zero = interner.intern(list(-0.0, "a"));
        assert!(!Arc::ptr_eq(&zero, &negative_zero));
        // a NaN matches itself
        let nan = interner.intern(list(f32::NAN, "a"));
        assert!(Arc::ptr_eq(&nan, &interner.intern(list(f32::NAN, "a"))));
    }

    #[test]
    fn freezing_keeps_the_content_and_copies_on_write() {
        let mut interner = Interner::default();
        let mut a = PropertyList::Owned(list(0.5, "a"));
        let mut b = PropertyList::Owned(list(0.5, "a"));
        a.freeze(&mut interner);
        b.freeze(&mut interner);
        let (PropertyList::Shared(sa), PropertyList::Shared(sb)) = (&a, &b) else {
            panic!("not frozen");
        };
        assert!(Arc::ptr_eq(sa, sb));
        assert_eq!(a.as_slice(), list(0.5, "a").as_slice());

        // modifying one copy leaves the other unchanged
        b.to_mut()[0].1.s = "changed".to_owned();
        assert_eq!(a.as_slice(), list(0.5, "a").as_slice());
        assert_eq!(b.as_slice()[0].1.s, "changed");
        assert!(matches!(b, PropertyList::Owned(_)));

        // another interner (another pass): frozen, exact size, not shared
        let mut c = PropertyList::Owned(list(0.5, "a"));
        c.freeze(&mut Interner::default());
        let PropertyList::Shared(sc) = &c else {
            panic!("not frozen");
        };
        assert!(!Arc::ptr_eq(sa, sc));
        assert_eq!(c, a);
    }

    fn animation(property: &str, to: AnimationValue) -> Animation {
        Animation {
            property: property.to_owned(),
            to: Some(to),
            duration: 200,
            ..Default::default()
        }
    }

    fn storyboard(event: &str, animations: Vec<Animation>) -> Arc<Storyboard> {
        Arc::new(Storyboard {
            event: event.to_owned(),
            repeat: 1,
            repeat_at: 0,
            animations,
        })
    }

    #[test]
    fn identical_storyboards_and_bindings_share_one_arc() {
        let mut dedup = Dedup::default();
        let fade = || storyboard("", vec![animation("opacity", AnimationValue::Float(1.0))]);
        let mut a = fade();
        let mut b = fade();
        dedup.storyboard(&mut a);
        dedup.storyboard(&mut b);
        assert!(Arc::ptr_eq(&a, &b));

        // any difference keeps its own storyboard
        let others = [
            storyboard(
                "activate",
                vec![animation("opacity", AnimationValue::Float(1.0))],
            ),
            storyboard("", vec![animation("opacity", AnimationValue::Float(0.5))]),
            storyboard("", vec![animation("opacity", AnimationValue::Float(-0.0))]),
            storyboard("", vec![animation("scale", AnimationValue::Float(1.0))]),
            storyboard(
                "",
                vec![animation("opacity", AnimationValue::Str("1".to_owned()))],
            ),
            storyboard("", vec![]),
            storyboard(
                "",
                vec![Animation {
                    easing: crate::core::theme_data::Easing::EaseIn,
                    ..animation("opacity", AnimationValue::Float(1.0))
                }],
            ),
            storyboard(
                "",
                vec![Animation {
                    enabled_binding: Some(Arc::new(Binding::new("{game:favorite}", false))),
                    ..animation("opacity", AnimationValue::Float(1.0))
                }],
            ),
            Arc::new(Storyboard {
                repeat: 0,
                ..(*fade()).clone()
            }),
        ];
        for other in others {
            let mut c = other.clone();
            dedup.storyboard(&mut c);
            assert!(Arc::ptr_eq(&c, &other), "{other:?}");
            assert!(!Arc::ptr_eq(&c, &a));
        }

        let mut x = Arc::new(Binding::new("{game:name}", false));
        let mut y = Arc::new(Binding::new("{game:name}", false));
        let z = Arc::new(Binding::new("{game:image}", false));
        dedup.binding(&mut x);
        dedup.binding(&mut y);
        assert!(Arc::ptr_eq(&x, &y));
        let mut z2 = z.clone();
        dedup.binding(&mut z2);
        assert!(Arc::ptr_eq(&z, &z2));
    }
}
