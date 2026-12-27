//! Where on this machine the pages keep what they remember between starts.

use std::path::PathBuf;

use anyhow::Context as _;

use crate::private_directory::make_private;
use crate::xdg;

/// The directory pages keep their logins and storage in, created when missing and closed to other users.
///
/// # Errors
/// Fails when no home directory is known, or when the directory cannot be created or belongs to someone else.
pub fn prepare() -> anyhow::Result<PathBuf> {
    let directory = xdg::base(
        std::env::var_os("XDG_DATA_HOME"),
        std::env::home_dir(),
        ".local/share",
    )
    .context("find the home directory")?
    .join("omotty/pages");
    // The cookies in it log whoever reads them in as the user.
    // One of someone else's is refused here, as Servo would panic on its first write.
    make_private(&directory).with_context(|| format!("prepare {}", directory.display()))?;
    Ok(directory)
}
