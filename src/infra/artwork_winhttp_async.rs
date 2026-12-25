//! Worker-backed asynchronous WinHTTP GETs with bounded response collection.
//!
//! The caller waits on a channel; all WinHTTP operations, including cancellation
//! closure, are driven by the worker. Callback state is kept in a registry until
//! `HANDLE_CLOSING`, avoiding a raw `Arc` context whose final release could race
//! an already-running callback.

#[cfg(windows)]
use std::sync::{
    atomic::AtomicUsize,
    mpsc::{RecvTimeoutError, Sender},
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver},
    Arc,
};
use std::time::Duration;

#[cfg(any(windows, test))]
const MAX_PENDING_CALLBACKS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Cancelled,
    Timeout,
    ResponseTooLarge,
    HttpStatus(u16),
    Failed(String),
}

#[derive(Clone)]
pub struct Cancellation(Arc<AtomicBool>);

impl Default for Cancellation {
    fn default() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }
}

impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Starts a GET on a dedicated worker. The receiver yields one terminal result.
/// `timeout` is a whole-request deadline in addition to WinHTTP phase timeouts.
pub fn get(
    url: String,
    authorization: Option<String>,
    max_bytes: usize,
    timeout: Duration,
    cancel: Cancellation,
) -> Receiver<Result<(u16, Vec<u8>), Error>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let result = if cancel.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            platform::get(&url, authorization.as_deref(), max_bytes, timeout, &cancel)
        };
        let _ = tx.send(result);
    });
    rx
}

#[cfg(any(windows, test))]
#[derive(Debug, PartialEq, Eq)]
enum Phase {
    Sending,
    ReceivingHeaders,
    Reading,
    Complete,
}

#[cfg(any(windows, test))]
#[derive(Default)]
struct State {
    phase: Option<Phase>,
    #[cfg(test)]
    bytes: usize,
}

#[cfg(any(windows, test))]
#[derive(Default)]
struct ClosingState {
    requested: bool,
    confirmed: bool,
}

#[cfg(any(windows, test))]
impl ClosingState {
    fn request_once(&mut self) -> bool {
        if self.requested || self.confirmed {
            return false;
        }
        self.requested = true;
        true
    }

    fn confirm(&mut self) {
        self.confirmed = true;
    }
}

#[cfg(any(windows, test))]
fn parse_https_endpoint(url: &str) -> Result<(&str, &str), Error> {
    let parsed = url
        .strip_prefix("https://")
        .ok_or_else(|| Error::Failed("HTTPS required".into()))?;
    let (host, path) = parsed
        .split_once('/')
        .ok_or_else(|| Error::Failed("Invalid endpoint".into()))?;
    if host.is_empty() || host.contains(['@', '#', '?']) || path.contains('#') {
        return Err(Error::Failed("Invalid HTTPS endpoint".into()));
    }
    if host.contains(':') {
        return Err(Error::Failed(
            "Explicit ports are unsupported; HTTPS port 443 is used".into(),
        ));
    }
    if !matches!(
        host,
        "www.steamgriddb.com" | "cdn.steamgriddb.com" | "cdn2.steamgriddb.com"
    ) {
        return Err(Error::Failed("Untrusted artwork host".into()));
    }
    Ok((host, path))
}

#[cfg(any(windows, test))]
fn append_bounded(body: &mut Vec<u8>, bytes: &[u8], limit: usize) -> Result<(), Error> {
    let new_len = body
        .len()
        .checked_add(bytes.len())
        .ok_or(Error::ResponseTooLarge)?;
    if new_len > limit {
        return Err(Error::ResponseTooLarge);
    }
    body.extend_from_slice(bytes);
    Ok(())
}

#[cfg(any(windows, test))]
fn callback_registry_has_capacity(current: usize, limit: usize) -> bool {
    current < limit
}

#[cfg(any(windows, test))]
impl State {
    fn transition(&mut self, next: Phase) -> Result<(), Error> {
        let valid = matches!(
            (self.phase.as_ref(), &next),
            (None, Phase::Sending)
                | (Some(Phase::Sending), Phase::ReceivingHeaders)
                | (
                    Some(Phase::ReceivingHeaders),
                    Phase::Reading | Phase::Complete
                )
                | (Some(Phase::Reading), Phase::Reading | Phase::Complete)
        );
        if !valid {
            return Err(Error::Failed("Invalid WinHTTP callback sequence".into()));
        }
        self.phase = Some(next);
        Ok(())
    }
    #[cfg(test)]
    fn account(&mut self, count: usize, limit: usize) -> Result<(), Error> {
        self.bytes = self
            .bytes
            .checked_add(count)
            .ok_or(Error::ResponseTooLarge)?;
        if self.bytes > limit {
            return Err(Error::ResponseTooLarge);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn state_machine_rejects_out_of_order_callbacks() {
        let mut state = State::default();
        assert_eq!(
            state.transition(Phase::Reading),
            Err(Error::Failed("Invalid WinHTTP callback sequence".into()))
        );
        state.transition(Phase::Sending).unwrap();
        state.transition(Phase::ReceivingHeaders).unwrap();
        state.transition(Phase::Reading).unwrap();
        state.transition(Phase::Complete).unwrap();
        assert!(state.transition(Phase::Reading).is_err());
    }
    #[test]
    fn state_machine_enforces_limit_without_overflow() {
        let mut state = State::default();
        assert_eq!(state.account(3, 4), Ok(()));
        assert_eq!(state.account(2, 4), Err(Error::ResponseTooLarge));
        state.bytes = usize::MAX;
        assert_eq!(state.account(1, usize::MAX), Err(Error::ResponseTooLarge));
    }
    #[test]
    fn cancellation_is_shared_across_worker_boundary() {
        let token = Cancellation::default();
        let worker_copy = token.clone();
        token.cancel();
        assert!(worker_copy.is_cancelled());
    }

    #[test]
    fn explicit_ports_are_rejected_with_clear_reason() {
        assert_eq!(
            parse_https_endpoint("https://example.test:8443/art.png"),
            Err(Error::Failed(
                "Explicit ports are unsupported; HTTPS port 443 is used".into()
            ))
        );
        assert_eq!(
            parse_https_endpoint("https://www.steamgriddb.com/art.png"),
            Ok(("www.steamgriddb.com", "art.png"))
        );
    }

    #[test]
    fn read_append_checks_current_length_and_overflow() {
        let mut body = vec![0; 3];
        assert_eq!(
            append_bounded(&mut body, &[1, 2], 4),
            Err(Error::ResponseTooLarge)
        );
        assert_eq!(append_bounded(&mut body, &[1], 4), Ok(()));
        assert_eq!(body.len(), 4);
    }

    #[test]
    fn confirmed_close_skips_repeated_close_and_wait() {
        let mut closing = ClosingState::default();
        assert!(closing.request_once());
        closing.confirm();
        assert!(!closing.request_once());
    }

    #[test]
    fn endpoint_parser_rejects_untrusted_hosts() {
        assert_eq!(
            parse_https_endpoint("https://example.test/art.png"),
            Err(Error::Failed("Untrusted artwork host".into()))
        );
        assert_eq!(
            parse_https_endpoint("https://lutris.net/art.png"),
            Err(Error::Failed("Untrusted artwork host".into()))
        );
    }

    #[test]
    fn callback_registry_capacity_is_strict() {
        assert!(callback_registry_has_capacity(0, MAX_PENDING_CALLBACKS));
        assert!(callback_registry_has_capacity(
            MAX_PENDING_CALLBACKS - 1,
            MAX_PENDING_CALLBACKS
        ));
        assert!(!callback_registry_has_capacity(
            MAX_PENDING_CALLBACKS,
            MAX_PENDING_CALLBACKS
        ));
        assert!(!callback_registry_has_capacity(0, 0));
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    pub(super) fn get(
        _: &str,
        _: Option<&str>,
        _: usize,
        _: Duration,
        _: &Cancellation,
    ) -> Result<(u16, Vec<u8>), Error> {
        Err(Error::Failed(
            "Asynchronous artwork transport is Windows-only".into(),
        ))
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        collections::HashMap,
        ffi::c_void,
        ptr,
        sync::{Mutex, OnceLock},
        time::Instant,
    };
    use windows_sys::Win32::{
        Foundation::{GetLastError, ERROR_IO_PENDING},
        Networking::WinHttp::*,
    };

    type Handle = *mut c_void;
    #[derive(Clone)]
    enum Event {
        Status(u32),
        Available(u32),
        Read(Vec<u8>),
        InvalidRead,
        Failed(u32),
        Closing,
    }
    struct CallbackState {
        sender: Sender<Event>,
        read_buffer: Mutex<Vec<u8>>,
    }
    static NEXT_ID: AtomicUsize = AtomicUsize::new(1);
    static CALLBACKS: OnceLock<Mutex<HashMap<usize, Arc<CallbackState>>>> = OnceLock::new();

    fn callbacks() -> &'static Mutex<HashMap<usize, Arc<CallbackState>>> {
        CALLBACKS.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn reserve_callback(id: usize, state: Arc<CallbackState>) -> bool {
        let mut registry = callbacks().lock().unwrap_or_else(|p| p.into_inner());
        if registry.contains_key(&id)
            || !callback_registry_has_capacity(registry.len(), MAX_PENDING_CALLBACKS)
        {
            return false;
        }
        registry.insert(id, state);
        true
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(Some(0)).collect()
    }

    unsafe extern "system" fn callback(
        _: Handle,
        context: usize,
        status: u32,
        info: *mut c_void,
        length: u32,
    ) {
        let state = {
            let mut map = callbacks().lock().unwrap_or_else(|p| p.into_inner());
            let found = map.get(&context).cloned();
            if status == WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING {
                map.remove(&context);
            }
            found
        };
        let Some(state) = state else {
            return;
        };
        let event = match status {
            WINHTTP_CALLBACK_STATUS_DATA_AVAILABLE if !info.is_null() && length >= 4 => {
                Event::Available(*(info as *const u32))
            }
            WINHTTP_CALLBACK_STATUS_READ_COMPLETE => {
                let count = length as usize;
                let buffer = state.read_buffer.lock().unwrap_or_else(|p| p.into_inner());
                if count > buffer.len() {
                    Event::InvalidRead
                } else {
                    Event::Read(buffer[..count].to_vec())
                }
            }
            WINHTTP_CALLBACK_STATUS_REQUEST_ERROR => {
                if info.is_null() || length < std::mem::size_of::<WINHTTP_ASYNC_RESULT>() as u32 {
                    Event::Failed(0)
                } else {
                    Event::Failed((*(info as *const WINHTTP_ASYNC_RESULT)).dwError)
                }
            }
            WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING => Event::Closing,
            _ => Event::Status(status),
        };
        let _ = state.sender.send(event);
    }

    fn fail(code: u32) -> Error {
        Error::Failed(format!("WinHTTP asynchronous request failed ({code})"))
    }

    struct RegisteredRequest {
        handle: Option<Handle>,
        id: usize,
        events: Receiver<Event>,
        deadline: Instant,
        closing: ClosingState,
    }

    impl RegisteredRequest {
        fn close_until(&mut self, deadline: Instant) {
            if self.closing.confirmed {
                return;
            }
            if self.closing.request_once() {
                let Some(handle) = self.handle.take() else {
                    return;
                };
                unsafe {
                    WinHttpCloseHandle(handle);
                }
            }
            while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
                if remaining.is_zero() {
                    break;
                }
                match self.events.recv_timeout(remaining) {
                    Ok(Event::Closing) => {
                        self.closing.confirm();
                        callbacks()
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .remove(&self.id);
                        break;
                    }
                    Ok(_) => continue,
                    Err(_) => break,
                }
            }
        }
    }

    impl Drop for RegisteredRequest {
        fn drop(&mut self) {
            // If HANDLE_CLOSING never arrives, retain the registry Arc rather than risk
            // freeing callback state still reachable by WinHTTP. This is a bounded leak.
            self.close_until(self.deadline);
        }
    }

    pub(super) fn get(
        url: &str,
        authorization: Option<&str>,
        max_bytes: usize,
        timeout: Duration,
        cancel: &Cancellation,
    ) -> Result<(u16, Vec<u8>), Error> {
        let deadline = Instant::now() + timeout;
        let (host, path) = parse_https_endpoint(url)?;
        if authorization.is_some()
            && (host != "www.steamgriddb.com"
                || !path.starts_with("api/")
                || authorization
                    .is_some_and(|value| value.is_empty() || value.contains(['\r', '\n'])))
        {
            return Err(Error::Failed(
                "Authorization is restricted to SteamGridDB API".into(),
            ));
        }
        let agent = wide("Cervus artwork lookup");
        let session = unsafe {
            WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                ptr::null(),
                ptr::null(),
                WINHTTP_FLAG_ASYNC,
            )
        };
        if session.is_null() {
            return Err(fail(unsafe { GetLastError() }));
        }
        let host_w = wide(host);
        let connection =
            unsafe { WinHttpConnect(session, host_w.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0) };
        if connection.is_null() {
            unsafe {
                WinHttpCloseHandle(session);
            }
            return Err(fail(unsafe { GetLastError() }));
        }
        let target = wide(&format!("/{path}"));
        let get = wide("GET");
        let request = unsafe {
            WinHttpOpenRequest(
                connection,
                get.as_ptr(),
                target.as_ptr(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                WINHTTP_FLAG_SECURE,
            )
        };
        if request.is_null() {
            unsafe {
                WinHttpCloseHandle(connection);
                WinHttpCloseHandle(session);
            }
            return Err(fail(unsafe { GetLastError() }));
        }

        let disabled_features = WINHTTP_DISABLE_REDIRECTS;
        if unsafe {
            WinHttpSetOption(
                request,
                WINHTTP_OPTION_DISABLE_FEATURE,
                &disabled_features as *const _ as *const c_void,
                std::mem::size_of_val(&disabled_features) as u32,
            )
        } == 0
        {
            let error = fail(unsafe { GetLastError() });
            unsafe {
                WinHttpCloseHandle(request);
                WinHttpCloseHandle(connection);
                WinHttpCloseHandle(session);
            }
            return Err(error);
        }

        let (tx, rx) = mpsc::channel();
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let callback_state = Arc::new(CallbackState {
            sender: tx,
            read_buffer: Mutex::new(Vec::new()),
        });
        if !reserve_callback(id, callback_state.clone()) {
            unsafe {
                WinHttpCloseHandle(request);
                WinHttpCloseHandle(connection);
                WinHttpCloseHandle(session);
            }
            return Err(Error::Failed(
                "WinHTTP callback registry is at capacity".into(),
            ));
        }
        let registered = unsafe {
            WinHttpSetStatusCallback(
                request,
                Some(callback),
                WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS,
                0,
            )
        };
        if registered.is_some_and(|callback| callback as usize == usize::MAX) {
            callbacks()
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&id);
            unsafe {
                WinHttpCloseHandle(request);
                WinHttpCloseHandle(connection);
                WinHttpCloseHandle(session);
            }
            return Err(fail(unsafe { GetLastError() }));
        }
        let mut request_guard = RegisteredRequest {
            handle: Some(request),
            id,
            events: rx,
            deadline,
            closing: ClosingState::default(),
        };
        let rx = &request_guard.events;
        let mut context = id;
        let set_context = unsafe {
            WinHttpSetOption(
                request,
                WINHTTP_OPTION_CONTEXT_VALUE,
                &mut context as *mut _ as *mut c_void,
                std::mem::size_of::<usize>() as u32,
            )
        };
        if set_context == 0 {
            request_guard.close_until(deadline);
            unsafe {
                WinHttpCloseHandle(connection);
                WinHttpCloseHandle(session);
            }
            return Err(fail(unsafe { GetLastError() }));
        }
        // Phase timeout values are bounded; the worker also enforces the overall deadline.
        let phase_ms = timeout.as_millis().min(i32::MAX as u128) as i32;
        if unsafe { WinHttpSetTimeouts(session, phase_ms, phase_ms, phase_ms, phase_ms) } == 0 {
            let error = fail(unsafe { GetLastError() });
            request_guard.close_until(deadline);
            unsafe {
                WinHttpCloseHandle(connection);
                WinHttpCloseHandle(session);
            }
            return Err(error);
        }
        let header_text = match authorization {
            Some(value) => format!("Authorization: Bearer {value}\r\nAccept: application/json\r\n"),
            None => "Accept: */*\r\n".to_owned(),
        };
        let headers = wide(&header_text);
        if unsafe {
            WinHttpSendRequest(
                request,
                headers.as_ptr(),
                u32::MAX,
                ptr::null_mut(),
                0,
                0,
                id,
            )
        } == 0
            && unsafe { GetLastError() } != ERROR_IO_PENDING
        {
            let error = fail(unsafe { GetLastError() });
            request_guard.close_until(deadline);
            unsafe {
                WinHttpCloseHandle(connection);
                WinHttpCloseHandle(session);
            }
            return Err(error);
        }

        let mut machine = State::default();
        if let Err(error) = machine.transition(Phase::Sending) {
            request_guard.close_until(deadline);
            unsafe {
                WinHttpCloseHandle(connection);
                WinHttpCloseHandle(session);
            }
            return Err(error);
        }
        let mut body = Vec::new();
        let mut status_code = 0u32;
        let result = loop {
            if cancel.is_cancelled() {
                break Err(Error::Cancelled);
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break Err(Error::Timeout);
            };
            let event = match rx.recv_timeout(remaining.min(Duration::from_millis(50))) {
                Ok(event) => event,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    break Err(Error::Failed("WinHTTP callback channel closed".into()))
                }
            };
            match event {
                Event::Status(WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE) => {
                    if let Err(error) = machine.transition(Phase::ReceivingHeaders) {
                        break Err(error);
                    }
                    if unsafe { WinHttpReceiveResponse(request, ptr::null_mut()) } == 0
                        && unsafe { GetLastError() } != ERROR_IO_PENDING
                    {
                        break Err(fail(unsafe { GetLastError() }));
                    }
                }
                Event::Status(WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE) => {
                    let mut size = 4u32;
                    if unsafe {
                        WinHttpQueryHeaders(
                            request,
                            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                            ptr::null(),
                            &mut status_code as *mut _ as *mut c_void,
                            &mut size,
                            ptr::null_mut(),
                        )
                    } == 0
                    {
                        break Err(fail(unsafe { GetLastError() }));
                    }
                    if !(200..300).contains(&status_code) {
                        break Err(Error::HttpStatus(status_code as u16));
                    }
                    if unsafe { WinHttpQueryDataAvailable(request, ptr::null_mut()) } == 0
                        && unsafe { GetLastError() } != ERROR_IO_PENDING
                    {
                        break Err(fail(unsafe { GetLastError() }));
                    }
                }
                Event::Available(0) => {
                    if let Err(error) = machine.transition(Phase::Complete) {
                        break Err(error);
                    }
                    break Ok((status_code as u16, body));
                }
                Event::Available(count) => {
                    if let Err(error) = machine.transition(Phase::Reading) {
                        break Err(error);
                    }
                    if body
                        .len()
                        .checked_add(count as usize)
                        .is_none_or(|size| size > max_bytes)
                    {
                        break Err(Error::ResponseTooLarge);
                    }
                    let buffer_ptr = {
                        let mut buffer = callback_state
                            .read_buffer
                            .lock()
                            .unwrap_or_else(|p| p.into_inner());
                        buffer.resize(count as usize, 0);
                        buffer.as_mut_ptr()
                    };
                    if unsafe {
                        WinHttpReadData(request, buffer_ptr as *mut c_void, count, ptr::null_mut())
                    } == 0
                        && unsafe { GetLastError() } != ERROR_IO_PENDING
                    {
                        break Err(fail(unsafe { GetLastError() }));
                    }
                }
                Event::Read(bytes) => {
                    if let Err(error) = append_bounded(&mut body, &bytes, max_bytes) {
                        break Err(error);
                    }
                    if unsafe { WinHttpQueryDataAvailable(request, ptr::null_mut()) } == 0
                        && unsafe { GetLastError() } != ERROR_IO_PENDING
                    {
                        break Err(fail(unsafe { GetLastError() }));
                    }
                }
                Event::InvalidRead => {
                    break Err(Error::Failed(
                        "WinHTTP read callback exceeded its owned buffer".into(),
                    ));
                }
                Event::Failed(code) => break Err(fail(code)),
                Event::Closing => {
                    request_guard.closing.confirm();
                    break Err(Error::Cancelled);
                }
                Event::Status(_) => {}
            }
        };
        // Close exactly once, and never from the cancellation caller. If the deadline
        // expires before HANDLE_CLOSING, RegisteredRequest intentionally retains the Arc.
        request_guard.close_until(deadline);
        unsafe {
            WinHttpCloseHandle(connection);
            WinHttpCloseHandle(session);
        }
        result
    }
}
