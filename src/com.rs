//! In-process COM class factory. ASIO hosts use the driver's CLSID as IID.
use crate::asio::{Driver, VTable, VTABLE};
use std::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicU32, Ordering::SeqCst},
};

type Guid = [u8; 16];
pub type Out = *mut *mut c_void;
const CLSID: Guid = [
    0x5d, 0x6b, 0xaa, 0x7b, 0x73, 0xf9, 0x73, 0x46, 0xb3, 0x54, 0x94, 0x3f, 0xbf, 0x18, 0xd3, 0xd1,
];
const UNKNOWN: Guid = [0, 0, 0, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46];
const FACTORY: Guid = [1, 0, 0, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46];
const NO_INTERFACE: i32 = 0x80004002u32 as i32;
const POINTER: i32 = 0x80004003u32 as i32;
const FAIL: i32 = 0x80004005u32 as i32;
static LIVE: AtomicU32 = AtomicU32::new(0);
static LOCKS: AtomicU32 = AtomicU32::new(0);

#[repr(C)]
pub struct Object {
    table: &'static VTable,
    refs: AtomicU32,
    pub driver: Driver,
}

pub unsafe extern "system" fn query(this: *mut Object, iid: *const Guid, out: Out) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    *out = ptr::null_mut();
    if iid.is_null() || (*iid != UNKNOWN && *iid != CLSID) {
        return NO_INTERFACE;
    }
    add(this);
    *out = this.cast();
    0
}

pub unsafe extern "system" fn add(this: *mut Object) -> u32 {
    (*this).refs.fetch_add(1, SeqCst) + 1
}

pub unsafe extern "system" fn release(this: *mut Object) -> u32 {
    let left = (*this).refs.fetch_sub(1, SeqCst) - 1;
    if left == 0 {
        drop(Box::from_raw(this));
        LIVE.fetch_sub(1, SeqCst);
    }
    left
}

#[repr(C)]
struct Class {
    table: &'static FactoryTable,
    refs: AtomicU32,
}

#[repr(C)]
struct FactoryTable {
    query: unsafe extern "system" fn(*mut Class, *const Guid, Out) -> i32,
    add: unsafe extern "system" fn(*mut Class) -> u32,
    release: unsafe extern "system" fn(*mut Class) -> u32,
    create: unsafe extern "system" fn(*mut Class, *mut c_void, *const Guid, Out) -> i32,
    lock: unsafe extern "system" fn(*mut Class, i32) -> i32,
}

unsafe extern "system" fn factory_query(this: *mut Class, iid: *const Guid, out: Out) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    *out = ptr::null_mut();
    if iid.is_null() || (*iid != UNKNOWN && *iid != FACTORY) {
        return NO_INTERFACE;
    }
    factory_add(this);
    *out = this.cast();
    0
}

unsafe extern "system" fn factory_add(this: *mut Class) -> u32 {
    (*this).refs.fetch_add(1, SeqCst) + 1
}

unsafe extern "system" fn factory_release(this: *mut Class) -> u32 {
    let left = (*this).refs.fetch_sub(1, SeqCst) - 1;
    if left == 0 {
        drop(Box::from_raw(this));
        LIVE.fetch_sub(1, SeqCst);
    }
    left
}

unsafe extern "system" fn create(
    _: *mut Class,
    outer: *mut c_void,
    iid: *const Guid,
    out: Out,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    *out = ptr::null_mut();
    if !outer.is_null() {
        return 0x80040110u32 as i32;
    }
    if iid.is_null() || (*iid != UNKNOWN && *iid != CLSID) {
        return NO_INTERFACE;
    }
    let Ok(driver) = Driver::new() else {
        return FAIL;
    };
    LIVE.fetch_add(1, SeqCst);
    *out = Box::into_raw(Box::new(Object {
        table: &VTABLE,
        refs: AtomicU32::new(1),
        driver,
    }))
    .cast();
    0
}

unsafe extern "system" fn server_lock(_: *mut Class, yes: i32) -> i32 {
    if yes != 0 {
        LOCKS.fetch_add(1, SeqCst);
    } else {
        let mut n = LOCKS.load(SeqCst);
        loop {
            if n == 0 {
                return FAIL;
            }
            match LOCKS.compare_exchange_weak(n, n - 1, SeqCst, SeqCst) {
                Ok(_) => break,
                Err(value) => n = value,
            }
        }
    }
    0
}

static TABLE: FactoryTable = FactoryTable {
    query: factory_query,
    add: factory_add,
    release: factory_release,
    create,
    lock: server_lock,
};

#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    id: *const Guid,
    iid: *const Guid,
    out: Out,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    *out = ptr::null_mut();
    if id.is_null() || *id != CLSID {
        return 0x80040111u32 as i32;
    }
    if iid.is_null() || (*iid != FACTORY && *iid != UNKNOWN) {
        return NO_INTERFACE;
    }
    LIVE.fetch_add(1, SeqCst);
    *out = Box::into_raw(Box::new(Class {
        table: &TABLE,
        refs: AtomicU32::new(1),
    }))
    .cast();
    0
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> i32 {
    (LIVE.load(SeqCst) != 0 || LOCKS.load(SeqCst) != 0) as i32
}
