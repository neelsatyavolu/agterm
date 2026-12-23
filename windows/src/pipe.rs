//! Local sockets only this user can open: named pipes on Windows, Unix sockets elsewhere. Windows'
//! default lets other accounts read from a pipe.

use interprocess::local_socket::{prelude::*, GenericFilePath, Listener, ListenerOptions};

/// Full access for the pipe's owner and the system, none for anyone else.
#[cfg(windows)]
const OWNER_ONLY: &widestring::U16CStr = widestring::u16cstr!("D:P(A;;GA;;;OW)(A;;GA;;;SY)");

pub fn listen(name: &str) -> std::io::Result<Listener> {
    let options = ListenerOptions::new().name(name.to_fs_name::<GenericFilePath>()?).try_overwrite(true);
    #[cfg(windows)]
    let options = {
        use interprocess::os::windows::{local_socket::ListenerOptionsExt, security_descriptor::SecurityDescriptor};
        options.security_descriptor(SecurityDescriptor::deserialize(OWNER_ONLY)?)
    };
    let listener = options.create_sync()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(name, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(listener)
}
