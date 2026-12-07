use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct RingShared<T> {
    buffer: Box<[UnsafeCell<MaybeUninit<T>>]>,
    mask: usize,
    head: AtomicUsize, // Consumer read cursor
    tail: AtomicUsize, // Producer write cursor
}

// Soundness: only one Producer writes to `tail` and `buffer[slot]` before releasing `tail`,
// and only one Consumer reads `buffer[slot]` after acquiring `tail` and before releasing `head`.
unsafe impl<T: Send> Send for RingShared<T> {}
unsafe impl<T: Send> Sync for RingShared<T> {}

impl<T> Drop for RingShared<T> {
    fn drop(&mut self) {
        let mut head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Relaxed);
        while head != tail {
            let slot = head & self.mask;
            unsafe {
                (*self.buffer[slot].get()).assume_init_drop();
            }
            head = head.wrapping_add(1);
        }
    }
}

/// Lock-free bounded Single-Producer Single-Consumer (SPSC) ring buffer for 200-500Hz tablet input.
pub struct SpscRingBuffer<T> {
    shared: Arc<RingShared<T>>,
}

/// Producer endpoint of [`SpscRingBuffer`].
pub struct RingProducer<T> {
    shared: Arc<RingShared<T>>,
}

/// Consumer endpoint of [`SpscRingBuffer`].
pub struct RingConsumer<T> {
    shared: Arc<RingShared<T>>,
}

impl<T> SpscRingBuffer<T> {
    /// Allocates an SPSC ring buffer whose capacity is rounded up to the next power of two (min 2).
    #[must_use]
    pub fn new(min_capacity: usize) -> Self {
        let cap = min_capacity.max(2).next_power_of_two();
        let mut slots = Vec::with_capacity(cap);
        for _ in 0..cap {
            slots.push(UnsafeCell::new(MaybeUninit::uninit()));
        }
        Self {
            shared: Arc::new(RingShared {
                buffer: slots.into_boxed_slice(),
                mask: cap - 1,
                head: AtomicUsize::new(0),
                tail: AtomicUsize::new(0),
            }),
        }
    }

    /// Splits the ring buffer into dedicated producer and consumer handles.
    #[must_use]
    pub fn split(self) -> (RingProducer<T>, RingConsumer<T>) {
        (
            RingProducer {
                shared: Arc::clone(&self.shared),
            },
            RingConsumer {
                shared: self.shared,
            },
        )
    }
}

impl<T> RingProducer<T> {
    /// Returns the total slot capacity.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.shared.buffer.len()
    }

    /// Attempts to push an item without locking. Returns `Err(value)` if full.
    pub fn try_push(&self, value: T) -> Result<(), T> {
        let tail = self.shared.tail.load(Ordering::Relaxed);
        let head = self.shared.head.load(Ordering::Acquire);
        if tail.wrapping_sub(head) >= self.shared.buffer.len() {
            return Err(value);
        }
        let slot = tail & self.shared.mask;
        unsafe {
            (*self.shared.buffer[slot].get()).write(value);
        }
        self.shared
            .tail
            .store(tail.wrapping_add(1), Ordering::Release);
        Ok(())
    }
}

impl<T> RingConsumer<T> {
    /// Attempts to pop one item without locking.
    pub fn try_pop(&self) -> Option<T> {
        let head = self.shared.head.load(Ordering::Relaxed);
        let tail = self.shared.tail.load(Ordering::Acquire);
        if head == tail {
            return None;
        }
        let slot = head & self.shared.mask;
        let value = unsafe { (*self.shared.buffer[slot].get()).assume_init_read() };
        self.shared
            .head
            .store(head.wrapping_add(1), Ordering::Release);
        Some(value)
    }

    /// Drains all currently queued items into `out` and returns the count drained.
    pub fn drain_into(&self, out: &mut Vec<T>) -> usize {
        let mut count = 0;
        while let Some(item) = self.try_pop() {
            out.push(item);
            count += 1;
        }
        count
    }
}
