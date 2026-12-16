use crate::error::{Result, fail};
use zeroize::Zeroizing;

pub(super) const MAX_ENVELOPE: usize = 8192;

pub(super) trait Protector: Send + Sync {
    fn transform(&self, wrap: bool, scope: &[u8; 32], input: &[u8]) -> Result<Zeroizing<Vec<u8>>>;
}

pub(super) struct Device;
impl Protector for Device {
    fn transform(&self, wrap: bool, scope: &[u8; 32], input: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        if input.is_empty() || input.len() > MAX_ENVELOPE || (wrap && input.len() != 32) {
            return Err(fail("vault_unavailable"));
        }
        let result = platform(wrap, scope, input)?;
        if result.is_empty() || result.len() > MAX_ENVELOPE || (!wrap && result.len() != 32) {
            return Err(fail("vault_unavailable"));
        }
        Ok(result)
    }
}

#[cfg(target_os = "macos")]
fn platform(wrap: bool, scope: &[u8; 32], input: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    unsafe extern "C" {
        fn orbit_device_key(
            wrap: i32,
            input: *const u8,
            size: i32,
            scope: *const u8,
            output: *mut u8,
            capacity: i32,
        ) -> i32;
    }
    let mut buf = Zeroizing::new(vec![0; MAX_ENVELOPE]);
    // The Swift implementation checks the output capacity before copying, and
    // retains none of the borrowed buffers beyond this synchronous call.
    let n = unsafe {
        orbit_device_key(
            wrap.into(),
            input.as_ptr(),
            input.len() as i32,
            scope.as_ptr(),
            buf.as_mut_ptr(),
            buf.len() as i32,
        )
    };
    if n <= 0 || n as usize > buf.len() {
        return Err(fail("vault_unavailable"));
    }
    buf.truncate(n as usize);
    Ok(buf)
}

#[cfg(windows)]
fn platform(wrap: bool, scope: &[u8; 32], input: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    use zeroize::Zeroize;
    let blob = |bytes: &[u8]| CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut result = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // Current user only. Both buffers passed to DPAPI are input-only, and
    // DPAPI owns the result allocation until the matching LocalFree.
    let ok = unsafe {
        if wrap {
            CryptProtectData(
                &blob(input),
                null(),
                &blob(scope),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut result,
            )
        } else {
            CryptUnprotectData(
                &blob(input),
                null_mut(),
                &blob(scope),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut result,
            )
        }
    };
    if ok == 0 || result.pbData.is_null() {
        return Err(fail("vault_unavailable"));
    }
    unsafe {
        let bytes = std::slice::from_raw_parts_mut(result.pbData, result.cbData as usize);
        let owned = Zeroizing::new(bytes.to_vec());
        bytes.zeroize();
        LocalFree(result.pbData.cast());
        Ok(owned)
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn platform(_: bool, _: &[u8; 32], _: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    Err(fail("vault_unavailable"))
}

#[cfg(all(windows, test))]
#[test]
fn current_user_dpapi_roundtrip_rejects_changed_scope_and_corruption() {
    let key = super::device::random_key().unwrap();
    let mut sealed = Device.transform(true, &[1; 32], key.as_slice()).unwrap();
    assert_ne!(sealed.as_slice(), key.as_slice());
    assert_eq!(
        Device
            .transform(false, &[1; 32], &sealed)
            .unwrap()
            .as_slice(),
        key.as_slice()
    );
    assert!(Device.transform(false, &[2; 32], &sealed).is_err());
    sealed[0] ^= 1;
    assert!(Device.transform(false, &[1; 32], &sealed).is_err());
}
