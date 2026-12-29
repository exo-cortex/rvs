//! EEL memory (`megabuf`, `gmegabuf`): data only, the VM lives in `rvs-eel`.
//!
//! ```text
//!  index (u32) ─► block = index / 65536 ─► Option<Box<[EelNum; 65536]>>   allocated on first write
//!               └ index ≥ blocks × 65536 ─► one shared dummy cell        (reads see the last write)
//! ```
//!
//! Mirrors `__NSEEL_RAMAlloc` / `__NSEEL_RAMAllocGMEM`
//! (`vis_avs/avs/3rdparty/WDL-EEL2/eel2/nseel-ram.c:100`), including the dummy
//! cell `nseel_ramalloc_onfail` that absorbs out-of-range accesses.

use crate::types::EelNum;

/// Slots per block (`NSEEL_RAM_ITEMSPERBLOCK`).
pub const BLOCK_LEN: usize = 65_536;
/// Blocks of an effect's `megabuf` (`NSEEL_RAM_BLOCKS_DEFAULTMAX` in
/// `ns-eel.h`; vis_avs' `eel-wdl-config.h` is not included anywhere): 8 M slots.
pub const MEGABUF_BLOCKS: usize = 128;
/// Blocks of the preset-global `gmegabuf` (`NSEEL_RAM_BLOCKS_GMEM_NAMED`): 32 M slots.
pub const GMEGABUF_BLOCKS: usize = 512;

#[derive(Debug, Clone)]
pub struct PagedMemory {
    blocks: Vec<Option<Box<[EelNum]>>>,
    dummy: EelNum,
}

impl PagedMemory {
    pub fn new(blocks: usize) -> Self {
        PagedMemory {
            blocks: vec![None; blocks],
            dummy: 0.0,
        }
    }

    /// Number of addressable slots.
    pub fn len(&self) -> usize {
        self.blocks.len() * BLOCK_LEN
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    pub fn get(&self, index: u32) -> EelNum {
        let i = index as usize;
        match self.blocks.get(i / BLOCK_LEN) {
            Some(Some(block)) => block[i % BLOCK_LEN],
            Some(None) => 0.0,
            None => self.dummy,
        }
    }

    pub fn slot(&mut self, index: u32) -> &mut EelNum {
        let i = index as usize;
        match self.blocks.get_mut(i / BLOCK_LEN) {
            Some(block) => &mut block
                .get_or_insert_with(|| vec![0.0; BLOCK_LEN].into_boxed_slice())[i % BLOCK_LEN],
            None => &mut self.dummy,
        }
    }

    /// Drop all contents (a new preset).
    pub fn clear(&mut self) {
        self.blocks.iter_mut().for_each(|b| *b = None);
        self.dummy = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lazy_blocks_and_dummy_cell() {
        let mut m = PagedMemory::new(2);
        assert_eq!(m.get(70_000), 0.0);
        *m.slot(70_000) = 3.0;
        assert_eq!(m.get(70_000), 3.0);
        // Out of range: every index shares one cell.
        *m.slot(200_000) = 7.0;
        assert_eq!(m.get(u32::MAX), 7.0);
    }
}
