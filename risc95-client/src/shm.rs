//! Two shared-memory buffers. Each remembers what it has not seen yet, so only the damaged rows are written.

use crate::{Damage, Inner};
use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use wayland_client::protocol::{wl_buffer, wl_shm};
use wayland_client::QueueHandle;

/// Which buffer, and the pool generation it belongs to.
#[derive(Clone, Copy, Debug)]
pub struct BufferId(pub usize);

struct Slot {
    buf: wl_buffer::WlBuffer,
    busy: bool,
    stale: Option<Damage>,
}

pub struct Buffers {
    file: File,
    w: i32,
    h: i32,
    slots: [Slot; 2],
}

impl Buffers {
    pub fn new(shm: &wl_shm::WlShm, w: i32, h: i32, qh: &QueueHandle<Inner>) -> Option<Buffers> {
        let fd = rustix::fs::memfd_create("risc95-client", rustix::fs::MemfdFlags::CLOEXEC).ok()?;
        let file = File::from(fd);
        let one = (w * h * 4) as u64;
        file.set_len(one * 2).ok()?;
        let pool = shm.create_pool(file.as_fd(), (one * 2) as i32, qh, ());
        let make = |i: usize| {
            let buf = pool.create_buffer((one * i as u64) as i32, w, h, w * 4, wl_shm::Format::Argb8888, qh, BufferId(i));
            Slot { buf, busy: false, stale: Some(Damage { x: 0, y: 0, w, h }) }
        };
        let slots = [make(0), make(1)];
        pool.destroy();
        Some(Buffers { file, w, h, slots })
    }

    pub fn size(&self) -> (i32, i32) {
        (self.w, self.h)
    }

    pub fn has_free(&self) -> bool {
        self.slots.iter().any(|s| !s.busy)
    }

    pub fn release(&mut self, id: BufferId) {
        if let Some(s) = self.slots.get_mut(id.0) {
            s.busy = false;
        }
    }

    /// Writes the damage (plus whatever this buffer missed) from rgba and returns the buffer to attach.
    pub fn take_free(&mut self, d: Damage, rgba: &[u8]) -> Option<wl_buffer::WlBuffer> {
        let idx = self.slots.iter().position(|s| !s.busy)?;
        let region = match self.slots[idx].stale.take() {
            Some(s) => s.union(d),
            None => d,
        };
        self.write(idx, region, rgba);
        let other = 1 - idx;
        self.slots[other].stale = Some(self.slots[other].stale.map_or(d, |s| s.union(d)));
        self.slots[idx].busy = true;
        Some(self.slots[idx].buf.clone())
    }

    fn write(&self, idx: usize, r: Damage, rgba: &[u8]) {
        let stride = self.w as usize * 4;
        let base = (idx * self.h as usize * stride) as u64;
        let (x, w) = (r.x as usize * 4, r.w as usize * 4);
        let mut out = Vec::with_capacity(w * r.h as usize);
        for row in r.y..r.y + r.h {
            let start = row as usize * stride + x;
            let Some(src) = rgba.get(start..start + w) else { return };
            let at = out.len();
            out.extend_from_slice(src);
            // Argb8888 is B, G, R, A in memory; the app gives R, G, B, A.
            for px in out[at..].chunks_exact_mut(4) {
                px.swap(0, 2);
            }
        }
        if r.w == self.w {
            let _ = self.file.write_all_at(&out, base + (r.y as usize * stride) as u64);
            return;
        }
        for (n, line) in out.chunks_exact(w).enumerate() {
            let off = base + ((r.y as usize + n) * stride + x) as u64;
            let _ = self.file.write_all_at(line, off);
        }
    }
}

impl Drop for Buffers {
    fn drop(&mut self) {
        for s in &self.slots {
            s.buf.destroy();
        }
    }
}
