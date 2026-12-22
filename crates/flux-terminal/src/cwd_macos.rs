//! Directorio físico del hijo directo de la PTY. Nunca procede de OSC.
use std::ffi::OsString;
use std::fs::OpenOptions;
use std::mem::size_of;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::PathBuf;

use super::ShellDirectory;

#[derive(PartialEq, Eq)]
pub(super) struct ChildProcess {
    pid: libc::pid_t,
    started: (u64, u64),
}

impl ChildProcess {
    pub(super) fn capture(pid: u32) -> Option<Self> {
        let pid = libc::pid_t::try_from(pid).ok()?;
        // SAFETY: proc_bsdinfo es una estructura C de campos numéricos;
        // PROC_PIDTBSDINFO escribe exactamente este tipo en el búfer local.
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = size_of::<libc::proc_bsdinfo>() as libc::c_int;
        let read = unsafe {
            libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size)
        };
        (read == size && info.pbi_ppid == std::process::id()).then_some(Self {
            pid,
            started: (info.pbi_start_tvsec, info.pbi_start_tvusec),
        })
    }

    pub(super) fn directory(&self) -> Option<ShellDirectory> {
        let same_child = || Self::capture(self.pid as u32).as_ref() == Some(self);
        if !same_child() {
            return None;
        }
        // SAFETY: estructura C de enteros y arrays; se pasa el tamaño exacto
        // del tipo requerido por PROC_PIDVNODEPATHINFO y se exige lectura completa.
        let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
        let size = size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
        let read = unsafe {
            libc::proc_pidinfo(
                self.pid,
                libc::PROC_PIDVNODEPATHINFO,
                0,
                (&raw mut info).cast(),
                size,
            )
        };
        if read != size || !same_child() {
            return None;
        }
        let cwd = info.pvi_cdir;
        let bytes = cwd.vip_path.as_flattened();
        let end = bytes.iter().position(|&b| b == 0)?;
        let path = PathBuf::from(OsString::from_vec(
            bytes[..end].iter().map(|&b| b as u8).collect(),
        ));
        if !path.is_absolute() {
            return None;
        }
        let dir = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&path)
            .ok()?;
        let meta = dir.metadata().ok()?;
        let stat = cwd.vip_vi.vi_stat;
        (meta.nlink() != 0 && meta.dev() == u64::from(stat.vst_dev) && meta.ino() == stat.vst_ino)
            .then_some(ShellDirectory { dir, path })
    }
}
