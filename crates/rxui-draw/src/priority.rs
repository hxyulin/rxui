//! The priority of threads that the calling thread waits for.

/// Wraps the work of a new thread, so that it runs at the priority of the thread that calls
/// this.
///
/// The main thread of a macOS application has a higher priority than the threads it starts.
/// When it waits for them, other programs could otherwise delay the frame. A new thread
/// starts with the priority of its creator on Linux and with the normal one on Windows, which
/// is that of a UI thread too.
pub(crate) fn inherit<R>(work: impl FnOnce() -> R) -> impl FnOnce() -> R {
    #[cfg(target_os = "macos")]
    let class = macos::qos_class_self();
    move || {
        #[cfg(target_os = "macos")]
        if class != macos::UNSPECIFIED {
            // After a failure, the thread keeps its own priority.
            let _ = macos::pthread_set_qos_class_self_np(class, 0);
        }
        work()
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod macos {
    pub const UNSPECIFIED: u32 = 0;

    // SAFETY: These are the declarations of `sys/qos.h` and `pthread/qos.h` in the system
    // library, with the C enum `qos_class_t` as the `u32` it is stored in. An enum in Rust
    // would not allow classes that a later system adds. Both functions take and return
    // integers, act on the calling thread only and report an invalid class as an error, so
    // every call is safe.
    unsafe extern "C" {
        pub safe fn qos_class_self() -> u32;
        pub safe fn pthread_set_qos_class_self_np(class: u32, relative_priority: i32) -> i32;
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    const USER_INTERACTIVE: u32 = 0x21;
    const UTILITY: u32 = 0x11;

    #[test]
    fn a_helper_gets_the_priority_of_its_caller() {
        for class in [USER_INTERACTIVE, UTILITY] {
            let caller = std::thread::spawn(move || {
                assert_eq!(macos::pthread_set_qos_class_self_np(class, 0), 0);
                let plain = std::thread::spawn(|| macos::qos_class_self())
                    .join()
                    .unwrap();
                assert_ne!(plain, class, "a new thread does not get it by itself");
                let helper = std::thread::spawn(inherit(|| macos::qos_class_self()));
                assert_eq!(helper.join().unwrap(), class);
                let scoped = std::thread::scope(|scope| {
                    let helper = scope.spawn(inherit(|| macos::qos_class_self()));
                    helper.join().unwrap()
                });
                assert_eq!(scoped, class);
            });
            caller.join().unwrap();
        }
    }

    #[test]
    fn an_unknown_priority_is_refused() {
        let class = macos::qos_class_self();
        assert_ne!(macos::pthread_set_qos_class_self_np(0x7777, 0), 0);
        assert_eq!(macos::qos_class_self(), class);
    }
}
