use std::os::windows::io::AsRawHandle;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, LocalFree};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, DACL_SECURITY_INFORMATION, GetAce, ImpersonateAnonymousToken,
    RevertToSelf,
};
use windows_sys::Win32::System::SystemServices::ACCESS_ALLOWED_ACE_TYPE;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread};

#[test]
fn only_the_current_user_can_open_the_pipe() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .build()
        .unwrap();
    let _guard = rt.enter();
    let server = crate::listen(true).unwrap();
    let (mut acl, mut sd, mut ace) = (null_mut(), null_mut(), null_mut());
    // SAFETY: the live server owns the handle. The ACL, ACE and inline SID
    // all belong to the returned descriptor, kept until the SID is copied.
    unsafe {
        let status = GetSecurityInfo(
            server.as_raw_handle(),
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut acl,
            null_mut(),
            &mut sd,
        );
        assert_eq!(status, 0);
        assert!(!acl.is_null() && (*acl).AceCount == 1);
        assert_ne!(GetAce(acl, 0, &mut ace), 0);
        assert_eq!(
            (*ace.cast::<ACE_HEADER>()).AceType,
            ACCESS_ALLOWED_ACE_TYPE as u8
        );
        let sid = &raw mut (*ace.cast::<ACCESS_ALLOWED_ACE>()).SidStart;
        let allowed = super::sid_string(sid.cast());
        LocalFree(sd);
        assert!(allowed.unwrap() == super::sid(GetCurrentProcess()).unwrap());
    }

    // Try the same endpoint under a different Windows logon SID (S-1-5-7).
    let path = crate::name().unwrap();
    let denied = std::thread::spawn(move || {
        // SAFETY: impersonation is confined to this dedicated thread.
        assert_ne!(unsafe { ImpersonateAnonymousToken(GetCurrentThread()) }, 0);
        let result = std::fs::File::open(path);
        assert_ne!(unsafe { RevertToSelf() }, 0);
        result.err().and_then(|e| e.raw_os_error())
    });
    assert_eq!(denied.join().unwrap(), Some(ERROR_ACCESS_DENIED as i32));
    let client = crate::connect().unwrap();
    assert_eq!(
        super::verify_server(&client, "S-1-5-7").unwrap_err().kind(),
        std::io::ErrorKind::PermissionDenied
    );
}
