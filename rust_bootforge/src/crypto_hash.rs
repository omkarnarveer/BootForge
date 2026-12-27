// crypto_hash.rs — Hardware-accelerated parallel MD5 / SHA-1 / SHA-256 / SHA-512 via Windows CNG (bcrypt.dll)
// Uses Intel SHA-NI / AVX2 natively at full NVMe/SSD speeds with ZERO external Rust crates!
#![allow(non_snake_case, non_camel_case_types)]

use crate::win32::to_wide;
use std::fs::File;
use std::io::Read;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

type NTSTATUS = i32;
type BCRYPT_ALG_HANDLE = *mut core::ffi::c_void;
type BCRYPT_HASH_HANDLE = *mut core::ffi::c_void;

#[link(name = "bcrypt")]
extern "system" {
    fn BCryptOpenAlgorithmProvider(phAlgorithm: *mut BCRYPT_ALG_HANDLE, pszAlgId: *const u16, pszImplementation: *const u16, dwFlags: u32) -> NTSTATUS;
    fn BCryptCloseAlgorithmProvider(hAlgorithm: BCRYPT_ALG_HANDLE, dwFlags: u32) -> NTSTATUS;
    fn BCryptCreateHash(hAlgorithm: BCRYPT_ALG_HANDLE, phHash: *mut BCRYPT_HASH_HANDLE, pbHashObject: *mut u8, cbHashObject: u32, pbSecret: *const u8, cbSecret: u32, dwFlags: u32) -> NTSTATUS;
    fn BCryptHashData(hHash: BCRYPT_HASH_HANDLE, pbInput: *const u8, cbInput: u32, dwFlags: u32) -> NTSTATUS;
    fn BCryptFinishHash(hHash: BCRYPT_HASH_HANDLE, pbOutput: *mut u8, cbOutput: u32, dwFlags: u32) -> NTSTATUS;
    fn BCryptDestroyHash(hHash: BCRYPT_HASH_HANDLE) -> NTSTATUS;
    fn BCryptGetProperty(hObject: *mut core::ffi::c_void, pszProperty: *const u16, pbOutput: *mut u8, cbOutput: u32, pcbResult: *mut u32, dwFlags: u32) -> NTSTATUS;
}

pub struct CngHasher {
    alg: BCRYPT_ALG_HANDLE,
    hash: BCRYPT_HASH_HANDLE,
    _obj: Vec<u8>,
    digest_len: usize,
}

unsafe impl Send for CngHasher {}

impl CngHasher {
    pub fn new(alg_name: &str) -> Result<Self, String> {
        let mut alg: BCRYPT_ALG_HANDLE = null_mut();
        let wname = to_wide(alg_name);
        if unsafe { BCryptOpenAlgorithmProvider(&mut alg, wname.as_ptr(), null(), 0) } != 0 {
            return Err(format!("BCryptOpenAlgorithmProvider failed for {}", alg_name));
        }
        let mut obj_len: u32 = 0;
        let mut res_len: u32 = 0;
        let w_obj = to_wide("ObjectLength");
        unsafe { BCryptGetProperty(alg, w_obj.as_ptr(), &mut obj_len as *mut u32 as *mut u8, 4, &mut res_len, 0); }
        let mut dig_len: u32 = 0;
        let w_dig = to_wide("HashDigestLength");
        unsafe { BCryptGetProperty(alg, w_dig.as_ptr(), &mut dig_len as *mut u32 as *mut u8, 4, &mut res_len, 0); }

        let mut obj = vec![0u8; obj_len as usize];
        let mut hash: BCRYPT_HASH_HANDLE = null_mut();
        if unsafe { BCryptCreateHash(alg, &mut hash, obj.as_mut_ptr(), obj_len, null(), 0, 0) } != 0 {
            unsafe { BCryptCloseAlgorithmProvider(alg, 0); }
            return Err("BCryptCreateHash failed".into());
        }
        Ok(Self { alg, hash, _obj: obj, digest_len: dig_len as usize })
    }

    pub fn update(&mut self, data: &[u8]) {
        if !data.is_empty() {
            unsafe { BCryptHashData(self.hash, data.as_ptr(), data.len() as u32, 0); }
        }
    }

    pub fn finish_hex(self) -> String {
        let mut out = vec![0u8; self.digest_len];
        unsafe { BCryptFinishHash(self.hash, out.as_mut_ptr(), self.digest_len as u32, 0); }
        out.iter().map(|b| format!("{:02x}", b)).collect()
    }
}

impl Drop for CngHasher {
    fn drop(&mut self) {
        unsafe {
            if !self.hash.is_null() { BCryptDestroyHash(self.hash); }
            if !self.alg.is_null() { BCryptCloseAlgorithmProvider(self.alg, 0); }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct HashBundle {
    pub md5: String,
    pub sha1: String,
    pub sha256: String,
    pub sha512: String,
    pub elapsed_secs: f64,
    pub size_bytes: u64,
}

impl HashBundle {
    pub fn match_hex(&self, expected: &str) -> Option<&'static str> {
        let clean: String = expected.trim().to_lowercase().chars().filter(|c| c.is_ascii_hexdigit()).collect();
        if clean.len() < 32 { return None; }
        if clean == self.md5 { return Some("MD5"); }
        if clean == self.sha1 { return Some("SHA-1"); }
        if clean == self.sha256 { return Some("SHA-256"); }
        if clean == self.sha512 { return Some("SHA-512"); }
        None
    }
}

pub fn compute_hashes_parallel<F>(path: &str, cancel: Arc<AtomicBool>, mut on_progress: F) -> Result<HashBundle, String>
where
    F: FnMut(f64, String),
{
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let total = f.metadata().map_err(|e| e.to_string())?.len();
    let mut h_md5 = CngHasher::new("MD5")?;
    let mut h_sha1 = CngHasher::new("SHA1")?;
    let mut h_sha256 = CngHasher::new("SHA256")?;
    let mut h_sha512 = CngHasher::new("SHA512")?;

    const BUF_SZ: usize = 8 * 1024 * 1024;
    let mut buf = vec![0u8; BUF_SZ];
    let mut done: u64 = 0;
    let t0 = Instant::now();
    let mut last_emit = Instant::now();

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled by user.".into());
        }
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 { break; }
        let slice = &buf[..n];
        // Compute all 4 hardware-accelerated digests simultaneously in parallel threads!
        thread::scope(|s| {
            let t1 = s.spawn(|| h_md5.update(slice));
            let t2 = s.spawn(|| h_sha1.update(slice));
            let t3 = s.spawn(|| h_sha256.update(slice));
            h_sha512.update(slice);
            let _ = t1.join();
            let _ = t2.join();
            let _ = t3.join();
        });
        done += n as u64;
        if last_emit.elapsed().as_millis() >= 80 || done >= total {
            last_emit = Instant::now();
            let pct = if total > 0 { 100.0 * (done as f64) / (total as f64) } else { 100.0 };
            let spd = (done as f64 / 1048576.0) / t0.elapsed().as_secs_f64().max(0.001);
            on_progress(pct, format!("Hardware CNG parallel hash — {:.1} MB/s", spd));
        }
    }

    Ok(HashBundle {
        md5: h_md5.finish_hex(),
        sha1: h_sha1.finish_hex(),
        sha256: h_sha256.finish_hex(),
        sha512: h_sha512.finish_hex(),
        elapsed_secs: t0.elapsed().as_secs_f64(),
        size_bytes: total,
    })
}
