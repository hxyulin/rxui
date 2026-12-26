//! Gives addresses and files to other programs.
use crate::open::Opened;
use block2::RcBlock;
use objc2_app_kit::{NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_foundation::{NSArray, NSError, NSString, NSURL};

/// Asks the system, and does not wait for the other program. This is on the main thread.
pub(in crate::host) fn open(what: Opened) {
    let workspace = NSWorkspace::sharedWorkspace();
    let url = match &what {
        Opened::Url(url) => NSURL::URLWithString(&NSString::from_str(url)),
        Opened::File(path) | Opened::Reveal(path) => NSURL::from_file_path(path),
    };
    let Some(url) = url else {
        return log::error!("an address or a path to open is not valid");
    };
    if let Opened::Reveal(_) = what {
        return workspace.activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
    }
    let done = RcBlock::new(|_: *mut NSRunningApplication, error: *mut NSError| {
        if !error.is_null() {
            log::error!("no program opened an address or a file");
        }
    });
    workspace.openURL_configuration_completionHandler(
        &url,
        &NSWorkspaceOpenConfiguration::configuration(),
        Some(&done),
    );
}
