pub mod bins;

#[cfg(all(feature = "runtime", not(test)))]
mod shim {
    use super::bins::{
        Binner, SLAB_BYTES, chunk_size_of_class, realloc_same_class, small_class_of,
    };
    use crate::sync::Mutex;
    use crate::syscall::Syscall;
    use core::alloc::{GlobalAlloc, Layout};
    use core::ptr;

    static SHARED_BINS: Mutex<Binner> = Mutex::new(Binner::new());

    pub struct UsrAllocator;

    unsafe fn fill_bin_from_slab(binner: &mut Binner, class: usize) -> Option<usize> {
        let Some(chunk) = chunk_size_of_class(class) else {
            return None;
        };
        let slab = Syscall::alloc(SLAB_BYTES, chunk) as usize;
        if slab != 0 {
            unsafe { binner.adopt(class, slab) };
        }
        unsafe { binner.take(class) }
    }

    unsafe impl GlobalAlloc for UsrAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            match small_class_of(&layout) {
                Some(class) => {
                    let mut binner = SHARED_BINS.lock();
                    let chunk = match unsafe { binner.take(class) } {
                        Some(chunk) => Some(chunk),
                        None => unsafe { fill_bin_from_slab(&mut binner, class) },
                    };
                    chunk.map_or(ptr::null_mut(), |chunk| chunk as *mut u8)
                }
                None => Syscall::alloc(layout.size(), layout.align()),
            }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            match small_class_of(&layout) {
                Some(class) => {
                    let mut binner = SHARED_BINS.lock();
                    unsafe { binner.put(class, ptr as usize) };
                }
                None => Syscall::dealloc(ptr, layout.size(), layout.align()),
            }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            if realloc_same_class(&layout, new_size) {
                return ptr;
            }
            let Ok(new_layout) = Layout::from_size_align(new_size, layout.align()) else {
                return ptr::null_mut();
            };
            let new_ptr = unsafe { self.alloc(new_layout) };
            if !new_ptr.is_null() {
                unsafe { ptr::copy_nonoverlapping(ptr, new_ptr, layout.size().min(new_size)) };
                unsafe { self.dealloc(ptr, layout) };
            }
            new_ptr
        }
    }
}

#[cfg(all(feature = "runtime", not(test)))]
pub use shim::UsrAllocator;
