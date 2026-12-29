//! Backends and the pixel stage.

use crate::effect::Effect;
use crate::pixel::{Image, Px, Size};
use crate::types::GLOBAL_BUFFERS;

/// A place where pixel work happens: [`Cpu`] here, `Gpu` in `rvs-gpu`.
pub trait Backend: 'static {
    const NAME: &'static str;
    /// Long-lived resources (thread pool, wgpu device + pipeline cache).
    type Device;
    /// The framebuffers of the current frame.
    type Target<'a>;
}

/// The pixel half of an effect, for one backend.
///
/// Implemented next to the backend: `impl Pixels<Cpu> for Movement` in
/// `rvs-effects`, `impl Pixels<Gpu> for Movement` in `rvs-gpu` (allowed by
/// the orphan rule because `Gpu` is local there). A preset can run on a
/// backend iff every effect in it has a `Pixels<B>` impl — checked when the
/// preset loads, never discovered mid-frame.
pub trait Pixels<B: Backend>: Effect {
    /// Backend resources owned by this node (tables, textures, pipelines).
    type State: Send;

    fn create_state(config: &Self::Config, device: &mut B::Device) -> Self::State;

    fn reconfigure_state(state: &mut Self::State, config: &Self::Config, device: &mut B::Device) {
        let _ = (state, config, device);
    }

    fn render(state: &mut Self::State, frame: &Self::Frame, target: &mut B::Target<'_>);
}

/// The CPU reference backend. Defines legacy-correct output.
#[derive(Debug)]
pub struct Cpu;

#[derive(Debug)]
pub struct CpuDevice {
    pub threads: usize,
}

impl Backend for Cpu {
    const NAME: &'static str = "cpu";
    type Device = CpuDevice;
    type Target<'a> = CpuTarget<'a>;
}

/// The legacy two-buffer model: read `front`, optionally write `back`, then
/// [`swap`](CpuTarget::swap) — exactly AVS' "return 1 if fbout has dest".
#[derive(Debug)]
pub struct CpuTarget<'a> {
    pub size: Size,
    front: &'a mut [Px],
    back: &'a mut [Px],
    pub buffers: &'a mut [Option<Image>; GLOBAL_BUFFERS],
    swapped: bool,
}

impl<'a> CpuTarget<'a> {
    pub fn new(
        size: Size,
        front: &'a mut [Px],
        back: &'a mut [Px],
        buffers: &'a mut [Option<Image>; GLOBAL_BUFFERS],
    ) -> Self {
        assert_eq!(front.len(), size.area());
        assert_eq!(back.len(), size.area());
        CpuTarget {
            size,
            front,
            back,
            buffers,
            swapped: false,
        }
    }

    pub fn front(&self) -> &[Px] {
        self.front
    }

    /// Front buffer and the global buffers at once (blends that read a
    /// buffer as mask while writing the front).
    pub fn front_and_buffers(&mut self) -> (&mut [Px], &[Option<Image>; GLOBAL_BUFFERS]) {
        (self.front, self.buffers)
    }

    /// Front, back and the global buffers at once (Dynamic Movement reads a
    /// buffer, blends with the front and writes the back).
    pub fn front_back_buffers(
        &mut self,
    ) -> (&mut [Px], &mut [Px], &[Option<Image>; GLOBAL_BUFFERS]) {
        (self.front, self.back, self.buffers)
    }

    /// Front buffer and the global buffers, both writable (Buffer Save).
    pub fn front_and_buffers_mut(&mut self) -> (&mut [Px], &mut [Option<Image>; GLOBAL_BUFFERS]) {
        (self.front, self.buffers)
    }

    /// Odd number of [`swap`](CpuTarget::swap)s so far: the image is in the
    /// buffer that was `back` at construction.
    pub fn swapped(&self) -> bool {
        self.swapped
    }

    /// In-place effects (Invert, Fadeout, renders) work here.
    pub fn front_mut(&mut self) -> &mut [Px] {
        self.front
    }

    /// Out-of-place effects (Blur, Movement) read `src`, write `dst`, then swap.
    pub fn src_dst(&mut self) -> (&[Px], &mut [Px]) {
        (self.front, self.back)
    }

    pub fn swap(&mut self) {
        std::mem::swap(&mut self.front, &mut self.back);
        self.swapped = !self.swapped;
    }
}
