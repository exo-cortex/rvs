//! vis_avs' WDL-EEL2 behind a small safe API (only on 32-bit x86, see
//! `build.rs`).
//!
//! ```text
//!  let preset = CPreset::new();          one global RAM (gmegabuf) per preset
//!  let vm = preset.vm();                 one VM per effect; regs and rand() are process-wide
//!  let code = vm.compile(b"x = sin(1)");
//!  code.run(); vm.get("x")
//! ```
//!
//! WDL-EEL2 keeps `reg00..99` and the `rand()` state in process-wide statics,
//! so comparisons that need a fresh state run each preset in its own process.

use std::ffi::{CString, c_char, c_void};
use std::marker::PhantomData;
use std::sync::Once;

unsafe extern "C" {
    fn oracle_init();
    fn oracle_set_audio(data: *const u8, now_ms: f64);
    fn oracle_vm_new() -> *mut c_void;
    fn oracle_vm_free(vm: *mut c_void);
    fn oracle_compile(vm: *mut c_void, gram: *mut *mut c_void, code: *const c_char) -> *mut c_void;
    fn oracle_code_free(code: *mut c_void);
    fn oracle_execute(code: *mut c_void);
    fn oracle_var(vm: *mut c_void, name: *const c_char) -> *mut f64;
    fn oracle_regs() -> *mut f64;
    fn oracle_gram_free(gram: *mut *mut c_void);
}

fn init() {
    static INIT: Once = Once::new();
    // SAFETY: registers the AVS functions once; no other state is touched.
    INIT.call_once(|| unsafe { oracle_init() });
}

/// Audio as `[spectrum|waveform][left|right][576]` bytes and the clock for
/// `gettime`, shared by all VMs (as in vis_avs).
pub fn set_audio(visdata: &[u8; 2 * 2 * 576], now_ms: f64) {
    // SAFETY: the C side copies exactly 2*2*576 bytes.
    unsafe { oracle_set_audio(visdata.as_ptr(), now_ms) }
}

/// `reg00..reg99` (process-wide in WDL-EEL2's EEL1 compat mode).
pub fn regs() -> [f64; 100] {
    init();
    // SAFETY: NSEEL_getglobalregs returns a static array of 100 doubles.
    unsafe { *oracle_regs().cast::<[f64; 100]>() }
}

/// The global RAM of one preset (`gmegabuf`), owner of its VMs.
#[derive(Debug)]
pub struct CPreset {
    // Boxed so the address handed to WDL-EEL2 stays put.
    gram: Box<*mut c_void>,
}

impl CPreset {
    pub fn new() -> Self {
        init();
        CPreset {
            gram: Box::new(std::ptr::null_mut()),
        }
    }

    pub fn vm(&self) -> CVm<'_> {
        // SAFETY: allocates a fresh VM; freed in `CVm::drop`.
        let ptr = unsafe { oracle_vm_new() };
        CVm {
            ptr,
            gram: std::ptr::from_ref(&*self.gram).cast_mut(),
            _preset: PhantomData,
        }
    }
}

impl Default for CPreset {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for CPreset {
    fn drop(&mut self) {
        // SAFETY: all VMs borrow `self`, so none outlive the global RAM.
        unsafe { oracle_gram_free(&mut *self.gram) }
    }
}

#[derive(Debug)]
pub struct CVm<'p> {
    ptr: *mut c_void,
    gram: *mut *mut c_void,
    _preset: PhantomData<&'p CPreset>,
}

impl CVm<'_> {
    /// Compile like `AVS_EEL_IF_Compile`. Source bytes stop at the first NUL.
    pub fn compile(&self, src: &[u8]) -> CCode<'_> {
        let end = src.iter().position(|&b| b == 0).unwrap_or(src.len());
        let src = CString::new(&src[..end]).unwrap_or_default();
        // SAFETY: vm and gram are live; the C side copies what it needs from `src`.
        let ptr = unsafe { oracle_compile(self.ptr, self.gram, src.as_ptr()) };
        CCode {
            ptr,
            _vm: PhantomData,
        }
    }

    /// Variable value (created as 0 if the code never mentioned it).
    pub fn get(&self, name: &str) -> f64 {
        self.var(name).map_or(0.0, |p| {
            // SAFETY: NSEEL_VM_regvar returns a pointer valid for the VM's lifetime.
            unsafe { *p }
        })
    }

    pub fn set(&self, name: &str, value: f64) {
        if let Some(p) = self.var(name) {
            // SAFETY: as in `get`.
            unsafe { *p = value }
        }
    }

    fn var(&self, name: &str) -> Option<*mut f64> {
        let name = CString::new(name).ok()?;
        // SAFETY: vm is live; the name is copied by WDL-EEL2.
        let p = unsafe { oracle_var(self.ptr, name.as_ptr()) };
        (!p.is_null()).then_some(p)
    }
}

impl Drop for CVm<'_> {
    fn drop(&mut self) {
        // SAFETY: all code handles borrow the VM, so they are freed already.
        unsafe { oracle_vm_free(self.ptr) }
    }
}

#[derive(Debug)]
pub struct CCode<'v> {
    ptr: *mut c_void,
    _vm: PhantomData<&'v ()>,
}

impl CCode<'_> {
    /// `false` if nothing compiled (empty code, or every statement dropped).
    pub fn is_compiled(&self) -> bool {
        !self.ptr.is_null()
    }

    pub fn run(&self) {
        // SAFETY: a null handle is ignored by the C side; otherwise live.
        unsafe { oracle_execute(self.ptr) }
    }
}

impl Drop for CCode<'_> {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            // SAFETY: freed once, before its VM.
            unsafe { oracle_code_free(self.ptr) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_vis_avs_eel() {
        let preset = CPreset::new();
        let vm = preset.vm();
        let code = vm
            .compile(b"x = 1/0; y = 0; y /= 0; z = 7 % 3; gmem[5] = 2; w = gmegabuf(5); reg07 = 4");
        assert!(code.is_compiled());
        code.run();
        assert_eq!(vm.get("z"), 1.0);
        assert_eq!(vm.get("w"), 2.0);
        assert_eq!(regs()[7], 4.0);
        // `x = 1/0` is flushed to 0, `y /= 0` (constant divisor) is not
        // (see wiki/legacy/eel.md, "Oracle findings").
        assert_eq!(vm.get("x"), 0.0);
        assert!(vm.get("y").is_nan());
    }
}
