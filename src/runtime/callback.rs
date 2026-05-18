#[cfg(all(windows, target_arch = "x86_64"))]
use std::cell::RefCell;

use crate::vm::{VmError, VmResult};

pub const MAX_CALLBACK_SLOTS: usize = 16;
const CALLBACK_HANDLE_BASE: i64 = i64::MIN / 4;

pub type CallbackInvoker = unsafe fn(*mut (), usize, [usize; 4]) -> usize;

#[derive(Debug, Clone)]
pub struct CallbackEntry {
    pub handle: i64,
    pub procedure_index: usize,
    pub slot_index: usize,
}

#[derive(Default)]
pub struct CallbackState {
    entries: Vec<CallbackEntry>,
}

impl CallbackState {
    pub fn register_callback(&mut self, procedure_index: usize) -> VmResult<i64> {
        if let Some(entry) = self
            .entries
            .iter()
            .find(|entry| entry.procedure_index == procedure_index)
        {
            return Ok(entry.handle);
        }

        let Some(slot_index) = (0..MAX_CALLBACK_SLOTS)
            .find(|slot| self.entries.iter().all(|entry| entry.slot_index != *slot))
        else {
            return Err(VmError::runtime(format!(
                "callback bridge currently supports at most {MAX_CALLBACK_SLOTS} live `AddressOf` procedures per execution context"
            )));
        };

        let handle = CALLBACK_HANDLE_BASE + procedure_index as i64 + ((slot_index as i64) << 32);
        self.entries.push(CallbackEntry {
            handle,
            procedure_index,
            slot_index,
        });
        Ok(handle)
    }

    pub fn resolve_pointer(
        &self,
        handle: i64,
        context: *mut (),
        invoker: CallbackInvoker,
    ) -> Option<u64> {
        let entry = self.entries.iter().find(|entry| entry.handle == handle)?;
        activate_slot(entry.slot_index, context, entry.procedure_index, invoker);
        Some(callback_pointer(entry.slot_index) as u64)
    }

    pub fn deactivate_all(&self) {
        for entry in &self.entries {
            deactivate_slot(entry.slot_index);
        }
    }
}

pub fn looks_like_callback_handle(value: i64) -> bool {
    value <= CALLBACK_HANDLE_BASE
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[derive(Clone, Copy)]
struct ActiveCallback {
    context: *mut (),
    procedure_index: usize,
    invoker: CallbackInvoker,
}

#[cfg(all(windows, target_arch = "x86_64"))]
thread_local! {
    static ACTIVE_CALLBACKS: RefCell<[Option<ActiveCallback>; MAX_CALLBACK_SLOTS]> =
        RefCell::new([None; MAX_CALLBACK_SLOTS]);
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn activate_slot(
    slot_index: usize,
    context: *mut (),
    procedure_index: usize,
    invoker: CallbackInvoker,
) {
    ACTIVE_CALLBACKS.with(|slots| {
        slots.borrow_mut()[slot_index] = Some(ActiveCallback {
            context,
            procedure_index,
            invoker,
        });
    });
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
fn activate_slot(
    _slot_index: usize,
    _context: *mut (),
    _procedure_index: usize,
    _invoker: CallbackInvoker,
) {
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn deactivate_slot(slot_index: usize) {
    ACTIVE_CALLBACKS.with(|slots| {
        slots.borrow_mut()[slot_index] = None;
    });
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
fn deactivate_slot(_slot_index: usize) {}

#[cfg(all(windows, target_arch = "x86_64"))]
fn dispatch_slot(slot_index: usize, args: [usize; 4]) -> usize {
    ACTIVE_CALLBACKS.with(|slots| {
        let Some(active) = slots.borrow()[slot_index] else {
            return 0;
        };
        unsafe { (active.invoker)(active.context, active.procedure_index, args) }
    })
}

#[cfg(all(windows, target_arch = "x86_64"))]
extern "system" fn callback_thunk_0(a0: usize, a1: usize, a2: usize, a3: usize) -> usize {
    dispatch_slot(0, [a0, a1, a2, a3])
}
#[cfg(all(windows, target_arch = "x86_64"))]
extern "system" fn callback_thunk_1(a0: usize, a1: usize, a2: usize, a3: usize) -> usize {
    dispatch_slot(1, [a0, a1, a2, a3])
}
#[cfg(all(windows, target_arch = "x86_64"))]
extern "system" fn callback_thunk_2(a0: usize, a1: usize, a2: usize, a3: usize) -> usize {
    dispatch_slot(2, [a0, a1, a2, a3])
}
#[cfg(all(windows, target_arch = "x86_64"))]
extern "system" fn callback_thunk_3(a0: usize, a1: usize, a2: usize, a3: usize) -> usize {
    dispatch_slot(3, [a0, a1, a2, a3])
}
#[cfg(all(windows, target_arch = "x86_64"))]
extern "system" fn callback_thunk_4(a0: usize, a1: usize, a2: usize, a3: usize) -> usize {
    dispatch_slot(4, [a0, a1, a2, a3])
}
#[cfg(all(windows, target_arch = "x86_64"))]
extern "system" fn callback_thunk_5(a0: usize, a1: usize, a2: usize, a3: usize) -> usize {
    dispatch_slot(5, [a0, a1, a2, a3])
}
#[cfg(all(windows, target_arch = "x86_64"))]
extern "system" fn callback_thunk_6(a0: usize, a1: usize, a2: usize, a3: usize) -> usize {
    dispatch_slot(6, [a0, a1, a2, a3])
}
#[cfg(all(windows, target_arch = "x86_64"))]
extern "system" fn callback_thunk_7(a0: usize, a1: usize, a2: usize, a3: usize) -> usize {
    dispatch_slot(7, [a0, a1, a2, a3])
}
#[cfg(all(windows, target_arch = "x86_64"))]
extern "system" fn callback_thunk_8(a0: usize, a1: usize, a2: usize, a3: usize) -> usize {
    dispatch_slot(8, [a0, a1, a2, a3])
}
#[cfg(all(windows, target_arch = "x86_64"))]
extern "system" fn callback_thunk_9(a0: usize, a1: usize, a2: usize, a3: usize) -> usize {
    dispatch_slot(9, [a0, a1, a2, a3])
}
#[cfg(all(windows, target_arch = "x86_64"))]
extern "system" fn callback_thunk_10(a0: usize, a1: usize, a2: usize, a3: usize) -> usize {
    dispatch_slot(10, [a0, a1, a2, a3])
}
#[cfg(all(windows, target_arch = "x86_64"))]
extern "system" fn callback_thunk_11(a0: usize, a1: usize, a2: usize, a3: usize) -> usize {
    dispatch_slot(11, [a0, a1, a2, a3])
}
#[cfg(all(windows, target_arch = "x86_64"))]
extern "system" fn callback_thunk_12(a0: usize, a1: usize, a2: usize, a3: usize) -> usize {
    dispatch_slot(12, [a0, a1, a2, a3])
}
#[cfg(all(windows, target_arch = "x86_64"))]
extern "system" fn callback_thunk_13(a0: usize, a1: usize, a2: usize, a3: usize) -> usize {
    dispatch_slot(13, [a0, a1, a2, a3])
}
#[cfg(all(windows, target_arch = "x86_64"))]
extern "system" fn callback_thunk_14(a0: usize, a1: usize, a2: usize, a3: usize) -> usize {
    dispatch_slot(14, [a0, a1, a2, a3])
}
#[cfg(all(windows, target_arch = "x86_64"))]
extern "system" fn callback_thunk_15(a0: usize, a1: usize, a2: usize, a3: usize) -> usize {
    dispatch_slot(15, [a0, a1, a2, a3])
}

#[cfg(all(windows, target_arch = "x86_64"))]
static CALLBACK_THUNKS: [extern "system" fn(usize, usize, usize, usize) -> usize;
    MAX_CALLBACK_SLOTS] = [
    callback_thunk_0,
    callback_thunk_1,
    callback_thunk_2,
    callback_thunk_3,
    callback_thunk_4,
    callback_thunk_5,
    callback_thunk_6,
    callback_thunk_7,
    callback_thunk_8,
    callback_thunk_9,
    callback_thunk_10,
    callback_thunk_11,
    callback_thunk_12,
    callback_thunk_13,
    callback_thunk_14,
    callback_thunk_15,
];

#[cfg(all(windows, target_arch = "x86_64"))]
fn callback_pointer(slot_index: usize) -> usize {
    CALLBACK_THUNKS[slot_index] as usize
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
fn callback_pointer(_slot_index: usize) -> usize {
    0
}
