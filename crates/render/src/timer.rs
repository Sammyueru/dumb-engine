//! Measures how long the graphics card works on a frame.

use crate::Gpu;
use std::sync::{Arc, atomic::{AtomicU8, Ordering::*}};

const FREE: u8 = 0;
const WAITING: u8 = 1;
const ARRIVED: u8 = 2;
const FAILED: u8 = 3;

/// One measurement at a time. The next begins when it has arrived, so nothing ever waits for it.
pub struct Timer {
    set: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    read: wgpu::Buffer,
    state: Arc<AtomicU8>,
}

impl Timer {
    pub fn new(g: &Gpu) -> Option<Timer> {
        let d = &g.device;
        if !d.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        use wgpu::BufferUsages as U;
        let buffer = |usage| d.create_buffer(&wgpu::BufferDescriptor { label: Some("timer"), size: 16, usage, mapped_at_creation: false });
        Some(Timer {
            set: d.create_query_set(&wgpu::QuerySetDescriptor { label: Some("timer"), ty: wgpu::QueryType::Timestamp, count: 2 }),
            resolved: buffer(U::QUERY_RESOLVE | U::COPY_SRC),
            read: buffer(U::COPY_DST | U::MAP_READ),
            state: Default::default(),
        })
    }

    pub fn ready(&self) -> bool {
        self.state.load(Acquire) == FREE
    }

    /// For the first pass, the last one, or both.
    pub fn writes(&self, first: bool, last: bool) -> wgpu::RenderPassTimestampWrites<'_> {
        wgpu::RenderPassTimestampWrites {
            query_set: &self.set,
            beginning_of_pass_write_index: first.then_some(0),
            end_of_pass_write_index: last.then_some(1),
        }
    }

    pub fn finish(&self, enc: &mut wgpu::CommandEncoder) {
        enc.resolve_query_set(&self.set, 0..2, &self.resolved, 0);
        enc.copy_buffer_to_buffer(&self.resolved, 0, &self.read, 0, 16);
    }

    pub fn submitted(&mut self) {
        if self.ready() {
            self.state.store(WAITING, Release);
            let s = self.state.clone();
            self.read.map_async(wgpu::MapMode::Read, .., move |r| s.store(if r.is_ok() { ARRIVED } else { FAILED }, Release));
        }
    }

    /// Seconds, when a measurement has arrived.
    pub fn read(&mut self, g: &Gpu) -> Option<f32> {
        let _ = g.device.poll(wgpu::PollType::Poll);
        if self.state.load(Acquire) != ARRIVED {
            return None;
        }
        let ticks = {
            let b = self.read.get_mapped_range(..).ok()?;
            let at = |i: usize| u64::from_ne_bytes(b[i..i + 8].try_into().unwrap());
            at(8).checked_sub(at(0))
        };
        self.read.unmap();
        self.state.store(FREE, Release);
        // Some drivers now and then report nonsense.
        ticks.map(|t| (t as f64 * g.queue.get_timestamp_period() as f64 * 1e-9) as f32).filter(|s| *s > 0.0 && *s < 1.0)
    }
}
