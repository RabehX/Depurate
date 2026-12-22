//! Talks to Android's media session service directly, without an app or any Java code.

use std::ffi::{c_char, c_void, CStr, CString};
use std::ptr;

use super::dex_abi::{MediaBinderAbi, MethodSig};

const STATUS_OK: i32 = 0;
const EX_SECURITY: i32 = -1;
const EX_ILLEGAL_ARGUMENT: i32 = -3;
/// `PlaybackState.STATE_PLAYING`, and the states around it that can be paused too.
const PLAYING: i32 = 3;
const PAUSABLE: std::ops::RangeInclusive<i32> = 3..=6;

#[repr(C)]
struct AIBinder([u8; 0]);
#[repr(C)]
struct AIBinderClass([u8; 0]);
#[repr(C)]
struct AParcel([u8; 0]);
#[repr(C)]
struct AStatus([u8; 0]);

type OnCreate = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type OnDestroy = unsafe extern "C" fn(*mut c_void);
type OnTransact = unsafe extern "C" fn(*mut AIBinder, u32, *const AParcel, *mut AParcel) -> i32;
type StringAllocator = unsafe extern "C" fn(*mut c_void, i32, *mut *mut c_char) -> bool;

/// Declares functions of `libbinder_ndk` together with the code that finds them at run time. The
/// library only exists on Android, and linking to it would stop the program from starting elsewhere.
macro_rules! library {
    ($($name:ident = $symbol:literal: fn($($arg:ty),*) $(-> $result:ty)?;)*) => {
        struct Library { $($name: unsafe extern "C" fn($($arg),*) $(-> $result)?),* }

        impl Library {
            fn find(handle: *mut c_void) -> Result<Self, String> {
                // SAFETY: each symbol has the signature that Android's headers give it.
                Ok(Self { $($name: unsafe {
                    let symbol = find_symbol(handle, $symbol).ok_or(concat!("missing symbol ", $symbol))?;
                    std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($arg),*) $(-> $result)?>(symbol)
                }),* })
            }
        }
    };
}

library! {
    check_service = "AServiceManager_checkService": fn(*const c_char) -> *mut AIBinder;
    define_class = "AIBinder_Class_define": fn(*const c_char, OnCreate, OnDestroy, OnTransact) -> *mut AIBinderClass;
    associate_class = "AIBinder_associateClass": fn(*mut AIBinder, *const AIBinderClass) -> bool;
    prepare = "AIBinder_prepareTransaction": fn(*mut AIBinder, *mut *mut AParcel) -> i32;
    transact = "AIBinder_transact": fn(*mut AIBinder, u32, *mut *mut AParcel, *mut *mut AParcel, u32) -> i32;
    ping = "AIBinder_ping": fn(*mut AIBinder) -> i32;
    release = "AIBinder_decStrong": fn(*mut AIBinder);
    delete_parcel = "AParcel_delete": fn(*mut AParcel);
    read_status = "AParcel_readStatusHeader": fn(*const AParcel, *mut *mut AStatus) -> i32;
    read_binder = "AParcel_readStrongBinder": fn(*const AParcel, *mut *mut AIBinder) -> i32;
    read_i32 = "AParcel_readInt32": fn(*const AParcel, *mut i32) -> i32;
    read_i64 = "AParcel_readInt64": fn(*const AParcel, *mut i64) -> i32;
    read_f32 = "AParcel_readFloat": fn(*const AParcel, *mut f32) -> i32;
    read_string = "AParcel_readString": fn(*const AParcel, *mut c_void, StringAllocator) -> i32;
    write_i32 = "AParcel_writeInt32": fn(*mut AParcel, i32) -> i32;
    write_i64 = "AParcel_writeInt64": fn(*mut AParcel, i64) -> i32;
    write_string = "AParcel_writeString": fn(*mut AParcel, *const c_char, i32) -> i32;
    status_is_ok = "AStatus_isOk": fn(*const AStatus) -> bool;
    status_code = "AStatus_getExceptionCode": fn(*const AStatus) -> i32;
    status_message = "AStatus_getMessage": fn(*const AStatus) -> *const c_char;
    delete_status = "AStatus_delete": fn(*mut AStatus);
}

unsafe fn find_symbol(handle: *mut c_void, name: &str) -> Option<*mut c_void> {
    let name = CString::new(name).ok()?;
    Some(libc::dlsym(handle, name.as_ptr())).filter(|symbol| !symbol.is_null())
}

#[derive(Debug)]
pub struct CallError {
    pub code: i32,
    pub message: String,
}

impl CallError {
    fn new(code: i32, action: &str) -> Self {
        Self { code, message: format!("{action} failed ({code})") }
    }

    /// The service will never allow this call, so repeating it is pointless.
    pub fn is_refusal(&self) -> bool {
        matches!(self.code, EX_SECURITY | EX_ILLEGAL_ARGUMENT)
    }
}

/// The connection to binder. Everything else in this file borrows from it.
pub struct Binder {
    library: Library,
    manager_class: *mut AIBinderClass,
    controller_class: *mut AIBinderClass,
    abi: MediaBinderAbi,
}

impl Binder {
    pub fn load(abi: MediaBinderAbi) -> Result<Self, String> {
        // SAFETY: the names are valid C strings, and the library is never unloaded.
        let handle = unsafe { libc::dlopen(c"libbinder_ndk.so".as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
        if handle.is_null() {
            return Err("dlopen(libbinder_ndk.so) failed".into());
        }
        let library = Library::find(handle)?;
        // SAFETY: the symbol takes no arguments; the class names and callbacks live forever.
        let define = unsafe {
            if let Some(start) = find_symbol(handle, "ABinderProcess_startThreadPool") {
                std::mem::transmute::<*mut c_void, unsafe extern "C" fn()>(start)();
            }
            |name: &CStr| (library.define_class)(name.as_ptr(), on_create, on_destroy, on_transact)
        };
        let manager_class = define(c"android.media.session.ISessionManager");
        let controller_class = define(c"android.media.session.ISessionController");
        if manager_class.is_null() || controller_class.is_null() {
            return Err("AIBinder_Class_define returned null".into());
        }
        Ok(Self { library, manager_class, controller_class, abi })
    }

    pub fn session_manager(&self) -> Option<Remote<'_>> {
        // SAFETY: the name is a valid C string.
        let service = unsafe { (self.library.check_service)(c"media_session".as_ptr()) };
        self.own(service, self.manager_class)
    }

    /// Takes over a reference that binder handed out.
    fn own(&self, object: *mut AIBinder, class: *mut AIBinderClass) -> Option<Remote<'_>> {
        if object.is_null() {
            return None;
        }
        let remote = Remote { binder: self, object };
        // SAFETY: both pointers came from binder and are not null.
        unsafe { (self.library.associate_class)(object, class) }.then_some(remote)
    }
}

/// An object in another process.
pub struct Remote<'a> {
    binder: &'a Binder,
    object: *mut AIBinder,
}

impl Drop for Remote<'_> {
    fn drop(&mut self) {
        // SAFETY: this gives back the one reference it owns.
        unsafe { (self.binder.library.release)(self.object) };
    }
}

impl<'a> Remote<'a> {
    pub fn is_alive(&self) -> bool {
        // SAFETY: the object is valid as long as `self` is.
        unsafe { (self.binder.library.ping)(self.object) == STATUS_OK }
    }

    /// Calls a method and returns its reply. `write` adds the arguments.
    fn call(&self, method: MethodSig, write: impl FnOnce(&Parcel)) -> Result<Parcel<'a>, CallError> {
        let (binder, library) = (self.binder, &self.binder.library);
        let mut input = Parcel { binder, parcel: ptr::null_mut() };
        let mut reply = Parcel { binder, parcel: ptr::null_mut() };
        // SAFETY: binder fills in both parcels, and `Parcel` frees whatever it got.
        unsafe {
            let code = (library.prepare)(self.object, &mut input.parcel);
            if code != STATUS_OK || input.parcel.is_null() {
                return Err(CallError::new(code, "preparing a call"));
            }
            write(&input);
            let code = (library.transact)(self.object, method.tx_code, &mut input.parcel, &mut reply.parcel, 0);
            // The call consumed the input, even when it failed.
            input.parcel = ptr::null_mut();
            if code != STATUS_OK || reply.parcel.is_null() {
                return Err(CallError::new(code, "a call"));
            }
        }
        reply.check_status()?;
        Ok(reply)
    }

    /// The media sessions of one Android user, or of all users with -1.
    pub fn sessions(&self, user_id: i32) -> Result<Vec<Session<'a>>, CallError> {
        let method = self.binder.abi.get_sessions;
        let mut reply = self.call(method, |input| match method.argc {
            2 => {
                input.write_i32(0);
                input.write_i32(user_id);
            }
            1 => input.write_i32(if method.takes_int { user_id } else { 0 }),
            _ => {}
        })?;
        decode_session_token_list(&mut reply).map_err(|code| CallError::new(code, "reading the sessions"))
    }
}

/// A player's media session, as the service lists it.
#[derive(Debug, PartialEq, Eq)]
pub struct SessionToken<R> {
    pub uid: i32,
    pub controller: R,
}

pub type Session<'a> = SessionToken<Remote<'a>>;

impl Session<'_> {
    pub fn takes_all_users(binder: &Binder) -> bool {
        binder.abi.get_sessions.takes_int
    }

    pub fn package_name(&self) -> Option<String> {
        self.controller.call(self.controller.binder.abi.get_package_name, |_| {}).ok()?.read_string()
    }

    pub fn playback_state(&self) -> Option<PlaybackState> {
        let mut reply = self.controller.call(self.controller.binder.abi.get_playback_state, |_| {}).ok()?;
        decode_playback_state(&mut reply).ok()?
    }

    pub fn seek(&self, app: &str, to_ms: i64) -> bool {
        self.control(self.controller.binder.abi.seek_to, app, Some(to_ms))
    }

    pub fn pause(&self, app: &str) -> bool {
        self.control(self.controller.binder.abi.pause, app, None)
    }

    /// Calls a control method. Android versions differ in whether it starts with the caller's name, and
    /// in which callers they accept.
    fn control(&self, method: MethodSig, app: &str, position: Option<i64>) -> bool {
        let names = match usize::from(method.argc).saturating_sub(usize::from(position.is_some())) {
            names @ (1 | 2) => names,
            _ => 0,
        };
        for caller in ["com.android.shell", app, "android"] {
            let result = self.controller.call(method, |input| {
                [Some(caller), None].into_iter().take(names).for_each(|name| input.write_string(name));
                position.into_iter().for_each(|ms| input.write_i64(ms));
            });
            match result {
                Ok(_) => return true,
                Err(e) if e.code == EX_SECURITY && names > 0 => {}
                Err(_) => return false,
            }
        }
        false
    }
}

struct Parcel<'a> {
    binder: &'a Binder,
    parcel: *mut AParcel,
}

impl Drop for Parcel<'_> {
    fn drop(&mut self) {
        if !self.parcel.is_null() {
            // SAFETY: nothing else owns the parcel.
            unsafe { (self.binder.library.delete_parcel)(self.parcel) };
        }
    }
}

// SAFETY, for all calls below: the parcel is valid as long as `self` is, and the other pointers are to
// local variables.
impl Parcel<'_> {
    fn check_status(&self) -> Result<(), CallError> {
        let library = &self.binder.library;
        let mut status = ptr::null_mut();
        let code = unsafe { (library.read_status)(self.parcel, &mut status) };
        if code != STATUS_OK || status.is_null() {
            return Err(CallError::new(code, "reading the status"));
        }
        unsafe {
            let error = (!(library.status_is_ok)(status)).then(|| {
                let message = (library.status_message)(status);
                let message = (!message.is_null()).then(|| CStr::from_ptr(message).to_string_lossy().into_owned());
                CallError { code: (library.status_code)(status), message: message.unwrap_or_default() }
            });
            (library.delete_status)(status);
            error.map_or(Ok(()), Err)
        }
    }

    // A failed write shows up as an error of the call itself.
    fn write_i32(&self, value: i32) {
        unsafe { (self.binder.library.write_i32)(self.parcel, value) };
    }

    fn write_i64(&self, value: i64) {
        unsafe { (self.binder.library.write_i64)(self.parcel, value) };
    }

    fn write_string(&self, text: Option<&str>) {
        let text = text.and_then(|text| CString::new(text).ok());
        let (start, len) = text.as_ref().map_or((ptr::null(), -1), |text| (text.as_ptr(), text.count_bytes() as i32));
        unsafe { (self.binder.library.write_string)(self.parcel, start, len) };
    }

    fn read_string(&self) -> Option<String> {
        let mut text: Option<Vec<u8>> = None;
        let target = (&raw mut text).cast();
        let code = unsafe { (self.binder.library.read_string)(self.parcel, target, allocate_string) };
        let text = text.filter(|_| code == STATUS_OK)?;
        Some(String::from_utf8_lossy(text.strip_suffix(&[0]).unwrap_or(&text)).into_owned())
    }

    /// Runs one of the library's read functions.
    fn read<T: Default>(&self, read: unsafe extern "C" fn(*const AParcel, *mut T) -> i32) -> Result<T, i32> {
        let mut value = T::default();
        match unsafe { read(self.parcel, &mut value) } {
            STATUS_OK => Ok(value),
            code => Err(code),
        }
    }
}

/// Makes room for a string that binder is about to write. A length of -1 stands for null.
unsafe extern "C" fn allocate_string(target: *mut c_void, len: i32, buffer: *mut *mut c_char) -> bool {
    let text = &mut *target.cast::<Option<Vec<u8>>>();
    *text = usize::try_from(len).ok().map(|len| vec![0u8; len]);
    if !buffer.is_null() {
        let start = text.as_mut().filter(|text| !text.is_empty()).map(|text| text.as_mut_ptr().cast());
        *buffer = start.unwrap_or(ptr::null_mut());
    }
    true
}

// Binder asks for these to define a class, but only calls them for objects that live in this process.
unsafe extern "C" fn on_create(_: *mut c_void) -> *mut c_void {
    ptr::null_mut()
}
unsafe extern "C" fn on_destroy(_: *mut c_void) {}
unsafe extern "C" fn on_transact(_: *mut AIBinder, _: u32, _: *const AParcel, _: *mut AParcel) -> i32 {
    -libc::ENOSYS
}

/// Reading values in the order they were written. Tests read from a list instead of a real parcel.
pub trait ParcelRead {
    type Remote;
    fn read_i32(&mut self) -> Result<i32, i32>;
    fn read_i64(&mut self) -> Result<i64, i32>;
    fn read_f32(&mut self) -> Result<f32, i32>;
    fn read_remote(&mut self) -> Result<Option<Self::Remote>, i32>;
}

impl<'a> ParcelRead for Parcel<'a> {
    type Remote = Remote<'a>;

    fn read_i32(&mut self) -> Result<i32, i32> {
        self.read(self.binder.library.read_i32)
    }

    fn read_i64(&mut self) -> Result<i64, i32> {
        self.read(self.binder.library.read_i64)
    }

    fn read_f32(&mut self) -> Result<f32, i32> {
        self.read(self.binder.library.read_f32)
    }

    fn read_remote(&mut self) -> Result<Option<Remote<'a>>, i32> {
        let mut object = ptr::null_mut();
        match unsafe { (self.binder.library.read_binder)(self.parcel, &mut object) } {
            STATUS_OK => Ok(self.binder.own(object, self.binder.controller_class)),
            code => Err(code),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackState {
    pub state: i32,
    pub position_ms: i64,
    pub speed: f32,
    pub updated_ms: i64,
}

impl PlaybackState {
    pub fn is_playing(&self) -> bool {
        self.state == PLAYING
    }

    pub fn is_pausable(&self) -> bool {
        PAUSABLE.contains(&self.state)
    }
}

/// Reads a `List<MediaSession.Token>`. The format is the same from Android 12 on.
pub fn decode_session_token_list<P: ParcelRead>(parcel: &mut P) -> Result<Vec<SessionToken<P::Remote>>, i32> {
    let mut tokens = Vec::new();
    for _ in 0..parcel.read_i32()?.min(64) {
        let is_present = parcel.read_i32()? != 0;
        if is_present {
            let uid = parcel.read_i32()?;
            tokens.extend(parcel.read_remote()?.map(|controller| SessionToken { uid, controller }));
        }
    }
    Ok(tokens)
}

/// Reads the start of a `PlaybackState`, which has never changed. What follows is not needed.
pub fn decode_playback_state<P: ParcelRead>(parcel: &mut P) -> Result<Option<PlaybackState>, i32> {
    if parcel.read_i32()? == 0 {
        return Ok(None);
    }
    Ok(Some(PlaybackState {
        state: parcel.read_i32()?,
        position_ms: parcel.read_i64()?,
        speed: parcel.read_f32()?,
        updated_ms: parcel.read_i64()?,
    }))
}
