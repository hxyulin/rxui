//! Stands in for `trace.rs` without the feature `devtools`. Nothing of it is in the program.
use crate::{
    follow::{Followed, Follower},
    key::KeyId,
    record::{Setting, Site},
    tree::Tree,
    window::{FrameCounts, Window},
};
use std::{hash::Hash, rc::Rc};

pub(crate) struct Info;
impl Info {
    #[inline(always)]
    pub fn new(_: Site) -> Self {
        Self
    }
    #[inline(always)]
    pub fn made(&self) -> Site {
        Site::here()
    }
    #[inline(always)]
    pub fn is_hidden(&self) -> bool {
        false
    }
}
/// Why something ran, which nobody knows.
#[derive(Clone, Copy)]
pub(crate) struct Why;
#[inline(always)]
pub(crate) fn changed(_: &crate::follow::Changes, _: u32, _: &Info, _: Site) -> Why {
    Why
}
#[inline(always)]
pub(crate) fn queued<I: Iterator<Item = Follower>>(_: &Why, _: impl FnOnce() -> I) {}
#[inline(always)]
pub(crate) fn notifies(_: u32, _: Why) {}
#[inline(always)]
pub(crate) fn notified(_: u32, _: &Follower) {}
#[inline(always)]
pub(crate) fn note_source<S>(_: &Rc<impl Followed + 'static>) {}
#[inline(always)]
pub(crate) fn note_key(_: KeyId, _: &impl Hash) {}
#[inline(always)]
pub(crate) fn entered(_: &Tree, _: u32, _: Site) {}
#[inline(always)]
pub(crate) fn builds<V>() {}
#[inline(always)]
pub(crate) fn built(_: &Tree, _: u32) {}
#[inline(always)]
pub(crate) fn left(_: u32) {}
pub(crate) struct Because;
impl Because {
    #[inline(always)]
    pub fn binding(_: &Tree, _: &Follower) -> Self {
        Self
    }
    #[inline]
    pub fn end(self) {}
    #[inline(always)]
    pub fn of(_: &Follower) -> Self {
        Self
    }
}
pub(crate) struct Marks;
impl Marks {
    pub fn new() -> Self {
        Self
    }
    #[inline(always)]
    pub fn layout(&mut self) {}
    #[inline(always)]
    pub fn paint(&mut self) {}
}
#[inline(always)]
pub(crate) fn unless_quiet<R>(f: impl FnOnce() -> R) -> R {
    f()
}
#[inline(always)]
pub(crate) fn forget(_: crate::WindowId) {}

pub(crate) struct Run;
impl Run {
    #[inline(always)]
    pub fn start(_: &mut Tree) -> Self {
        Self
    }
    #[inline(always)]
    pub fn set(self, _: &mut Tree, _: u32, _: &Setting) {}
    #[inline(always)]
    pub fn end(self, _: &mut Tree, _: &Follower) {}
}
#[derive(Clone, Copy)]
pub(crate) enum Phase {
    Evaluation,
    Layout,
    Preparation,
}
pub(crate) struct Clock;
impl Clock {
    #[inline(always)]
    pub fn start(_: &mut Window) -> Self {
        Self
    }
    #[inline(always)]
    pub fn add(&mut self, _: Phase) {}
    #[inline(always)]
    pub fn end(self, _: &Window, _: FrameCounts) {}
}
