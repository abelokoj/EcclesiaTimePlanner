//! Target-gated OS idle-time detection and opt-in foreground window sampling.
//!
//! All sampling runs locally on-device with zero network I/O. Non-Windows targets
//! compile cleanly and return `None` from OS queries so macOS, Linux, Android,
//! and iOS builds remain 100% green without extra native SDK dependencies.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Snapshot of the currently focused desktop window and its owning executable.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct ForegroundWindowSample {
    /// Basename of the foreground process executable (for example, `"code.exe"`).
    pub app_name: String,
    /// Visible title text of the foreground window (may be empty if untitled).
    pub window_title: String,
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<ForegroundWindowSample>();
};

/// Returns how long the OS reports no keyboard or mouse input has occurred.
///
/// On Windows, this queries `GetLastInputInfo` and compares `dwTime` against
/// `GetTickCount` using wrapping `u32` subtraction so the 49.7-day tick-counter
/// rollover never underflows. On non-Windows targets, returns `None`.
#[must_use]
pub fn os_idle_duration() -> Option<Duration> {
    #[cfg(target_os = "windows")]
    {
        windows_activity::os_idle_duration()
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Captures the active foreground window's executable basename and title.
///
/// Callers must enforce user opt-in and privacy filtering (see
/// [`is_excluded_window`]) before persisting any returned sample. On Windows,
/// returns `None` when no foreground window is active or the owning process
/// image cannot be inspected. On non-Windows targets, returns `None`.
#[must_use]
pub fn foreground_window_sample() -> Option<ForegroundWindowSample> {
    #[cfg(target_os = "windows")]
    {
        windows_activity::foreground_window_sample()
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Returns `true` if `sample` matches any non-empty term in `excluded_terms`.
///
/// Matching is case-insensitive substring matching across both
/// [`ForegroundWindowSample::app_name`] and [`ForegroundWindowSample::window_title`].
/// Blank or whitespace-only entries in `excluded_terms` are ignored so an empty
/// rule never suppresses every window.
#[must_use]
pub fn is_excluded_window(sample: &ForegroundWindowSample, excluded_terms: &[String]) -> bool {
    if excluded_terms.is_empty() {
        return false;
    }

    let app_lower = sample.app_name.to_lowercase();
    let title_lower = sample.window_title.to_lowercase();

    excluded_terms.iter().any(|raw_term| {
        let term = raw_term.trim();
        if term.is_empty() {
            return false;
        }
        let needle = term.to_lowercase();
        app_lower.contains(&needle) || title_lower.contains(&needle)
    })
}

/// Computes an elapsed idle duration from two 32-bit millisecond tick counters.
#[cfg(any(target_os = "windows", test))]
fn idle_duration_from_ticks(now_tick_ms: u32, last_input_tick_ms: u32) -> Duration {
    let delta_ms = now_tick_ms.wrapping_sub(last_input_tick_ms);
    Duration::from_millis(u64::from(delta_ms))
}

/// Extracts only the executable basename from a full native process image path.
#[cfg(any(target_os = "windows", test))]
fn extract_exe_basename(image_path: &str) -> String {
    let trimmed = image_path.trim().trim_end_matches('\0');
    trimmed.rsplit(['\\', '/']).next().unwrap_or("").to_owned()
}

#[cfg(target_os = "windows")]
mod windows_activity {
    use std::mem;
    use std::time::Duration;

    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    };
    use windows::core::PWSTR;

    use super::{ForegroundWindowSample, extract_exe_basename, idle_duration_from_ticks};

    /// Default UTF-16 buffer capacity for window titles when `GetWindowTextLengthW`
    /// returns zero or a small value.
    const DEFAULT_TITLE_UTF16_CAP: usize = 512;
    /// Hard upper bound on UTF-16 units allocated for a single window title.
    const MAX_TITLE_UTF16_CAP: usize = 4096;
    /// Fast-path stack buffer capacity for `QueryFullProcessImageNameW`.
    const STACK_IMAGE_PATH_UTF16_CAP: usize = 1024;
    /// Extended-path fallback buffer capacity (`\\?\` Win32 long paths).
    const LONG_IMAGE_PATH_UTF16_CAP: usize = 32_768;

    /// RAII guard that ensures an opened Win32 `HANDLE` is always closed on drop.
    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: `self.0` is a valid handle returned by `OpenProcess` and owned
                // exclusively by this guard; it is closed exactly once on drop.
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

    pub(super) fn os_idle_duration() -> Option<Duration> {
        let cb_size = u32::try_from(mem::size_of::<LASTINPUTINFO>()).ok()?;
        let mut info = LASTINPUTINFO {
            cbSize: cb_size,
            dwTime: 0,
        };

        // SAFETY: `info` is a valid, stack-allocated `LASTINPUTINFO` whose `cbSize`
        // matches `size_of::<LASTINPUTINFO>()`, as required by `GetLastInputInfo`.
        let ok = unsafe { GetLastInputInfo(&mut info) };
        if !ok.as_bool() {
            return None;
        }

        // SAFETY: `GetTickCount` takes no pointers and has no preconditions.
        let now_ticks = unsafe { GetTickCount() };
        Some(idle_duration_from_ticks(now_ticks, info.dwTime))
    }

    pub(super) fn foreground_window_sample() -> Option<ForegroundWindowSample> {
        // SAFETY: `GetForegroundWindow` takes no parameters and returns either a
        // valid top-level `HWND` or a null handle when no window is focused.
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.is_invalid() {
            return None;
        }

        let mut pid = 0u32;
        // SAFETY: `hwnd` is non-null from `GetForegroundWindow`, and `&mut pid` is
        // a valid, properly aligned writable `u32` out-pointer.
        unsafe {
            let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if pid == 0 {
            return None;
        }

        let app_name = query_process_exe_basename(pid)?;
        let window_title = read_window_title(hwnd);
        if app_name.is_empty() && window_title.is_empty() {
            return None;
        }

        Some(ForegroundWindowSample {
            app_name,
            window_title,
        })
    }

    fn read_window_title(hwnd: HWND) -> String {
        // SAFETY: `hwnd` is a non-null window handle obtained from `GetForegroundWindow`;
        // Windows returns 0 if the window has no title or was destroyed concurrently.
        let length_hint = unsafe { GetWindowTextLengthW(hwnd) };
        let capacity = usize::try_from(length_hint)
            .unwrap_or(0)
            .saturating_add(1)
            .clamp(DEFAULT_TITLE_UTF16_CAP, MAX_TITLE_UTF16_CAP);

        let mut buf = vec![0u16; capacity];
        // SAFETY: `hwnd` is non-null and `buf` is a valid mutable UTF-16 slice whose
        // length fits within `i32` (at most `MAX_TITLE_UTF16_CAP`).
        let written = unsafe { GetWindowTextW(hwnd, &mut buf) };
        let Ok(written_len) = usize::try_from(written) else {
            return String::new();
        };
        if written_len == 0 {
            return String::new();
        }
        let clamped_len = written_len.min(buf.len());
        String::from_utf16_lossy(&buf[..clamped_len])
    }

    fn query_process_exe_basename(pid: u32) -> Option<String> {
        // SAFETY: Opening a process with `PROCESS_QUERY_LIMITED_INFORMATION` and
        // `inherit = false` has no memory preconditions; errors are returned as `Err`.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
        let guard = OwnedHandle(handle);

        let mut stack_buf = [0u16; STACK_IMAGE_PATH_UTF16_CAP];
        if let Some(full_path) = query_image_name_into(guard.0, &mut stack_buf) {
            return Some(extract_exe_basename(&full_path));
        }

        let mut long_buf = vec![0u16; LONG_IMAGE_PATH_UTF16_CAP];
        query_image_name_into(guard.0, &mut long_buf).map(|path| extract_exe_basename(&path))
    }

    fn query_image_name_into(handle: HANDLE, buf: &mut [u16]) -> Option<String> {
        let mut len = u32::try_from(buf.len()).ok()?;
        // SAFETY: `handle` is a live `PROCESS_QUERY_LIMITED_INFORMATION` handle owned
        // by the caller's `OwnedHandle`, `buf.as_mut_ptr()` points to `len` writable
        // `u16` elements, and `&mut len` is a valid writable `u32` pointer.
        unsafe {
            QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .ok()?;
        }
        let written = usize::try_from(len).ok()?.min(buf.len());
        if written == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..written]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(app_name: &str, window_title: &str) -> ForegroundWindowSample {
        ForegroundWindowSample {
            app_name: app_name.to_owned(),
            window_title: window_title.to_owned(),
        }
    }

    #[test]
    fn exclusion_matches_app_name_and_title_case_insensitively() {
        let excluded = vec![
            "1password".to_owned(),
            "Bitwarden".to_owned(),
            "InPrivate".to_owned(),
        ];

        assert!(
            is_excluded_window(&sample("1Password.exe", "Vault"), &excluded),
            "app_name should match case-insensitively"
        );
        assert!(
            is_excluded_window(&sample("msedge.exe", "Bank Login - [InPrivate]"), &excluded),
            "window_title should match case-insensitively"
        );
        assert!(
            is_excluded_window(&sample("BITWARDEN.EXE", ""), &excluded),
            "uppercase app_name should match mixed-case term"
        );
        assert!(
            !is_excluded_window(
                &sample("code.exe", "activity.rs - EcclesiaTimePlanner"),
                &excluded
            ),
            "unrelated window must not be excluded"
        );
    }

    #[test]
    fn exclusion_ignores_empty_and_whitespace_terms() {
        let s = sample("code.exe", "README.md");

        assert!(!is_excluded_window(&s, &[]), "empty list excludes nothing");
        assert!(
            !is_excluded_window(&s, &["".to_owned(), "   ".to_owned(), "\t\n".to_owned()]),
            "blank exclusion terms must not match arbitrary windows"
        );
        assert!(
            is_excluded_window(&s, &["   ".to_owned(), "  CODE.EXE ".to_owned()]),
            "trimmed non-empty term should still match"
        );
    }

    #[test]
    fn exclusion_handles_unicode_case_folding() {
        let excluded = vec!["privé".to_owned()];
        assert!(is_excluded_window(
            &sample("browser.exe", "Navigation PRIVÉ"),
            &excluded
        ));
    }

    #[test]
    fn tick_delta_handles_normal_and_u32_wraparound() {
        assert_eq!(
            idle_duration_from_ticks(15_000, 10_000),
            Duration::from_millis(5_000)
        );
        assert_eq!(
            idle_duration_from_ticks(1_000, 1_000),
            Duration::from_millis(0)
        );
        // Simulate 49.7-day u32 wraparound: last input 500ms before u32::MAX, now 250ms past 0.
        assert_eq!(
            idle_duration_from_ticks(250, u32::MAX - 499),
            Duration::from_millis(750)
        );
    }

    #[test]
    fn exe_basename_extracts_filename_across_path_styles() {
        assert_eq!(
            extract_exe_basename(r"C:\Program Files\Microsoft VS Code\Code.exe"),
            "Code.exe"
        );
        assert_eq!(
            extract_exe_basename(r"\\?\C:\Program Files\EcclesiaTimePlanner\ecclesia.exe"),
            "ecclesia.exe"
        );
        assert_eq!(extract_exe_basename("/usr/bin/alacritty"), "alacritty");
        assert_eq!(extract_exe_basename("notepad.exe"), "notepad.exe");
        assert_eq!(extract_exe_basename(""), "");
    }

    #[test]
    fn os_idle_duration_returns_bounded_value_without_panicking() {
        let idle = os_idle_duration();
        #[cfg(target_os = "windows")]
        {
            // On interactive Windows desktops this returns Some(Duration); in restricted
            // headless sessions GetLastInputInfo may return FALSE (None). Either is valid.
            if let Some(d) = idle {
                assert!(d <= Duration::from_millis(u64::from(u32::MAX)));
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            assert_eq!(idle, None);
        }
    }

    #[test]
    fn foreground_window_sample_does_not_panic() {
        let sample = foreground_window_sample();
        #[cfg(target_os = "windows")]
        {
            if let Some(s) = sample {
                assert!(
                    !s.app_name.contains('\\') && !s.app_name.contains('/'),
                    "app_name must be a basename without path separators: {:?}",
                    s.app_name
                );
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            assert_eq!(sample, None);
        }
    }
}
