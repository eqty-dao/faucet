//! Pinned HashWX wrapper. No network access, mining revenue or wallet keys.

use eqty_faucet_protocol::{Challenge, Hash32, NONCES_PER_SEED, Proof, ProtocolError, Word};
use sha2::{Digest, Sha256};
use std::{ffi::c_void, marker::PhantomData, ptr::NonNull, rc::Rc};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PowError {
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    #[error("HashWX context allocation failed")]
    Allocation,
    #[error("native HashWX compilation is unavailable on this platform")]
    CompilationUnavailable,
    #[error("proof does not match this challenge or its required work")]
    InvalidProof,
}

#[derive(Clone, Copy)]
pub enum Mode {
    Interpreted,
    Compiled,
}

unsafe extern "C" {
    fn hashwx_alloc(mode: i32) -> *mut c_void;
    fn hashwx_make(context: *mut c_void, seed: *const u8);
    fn hashwx_exec(context: *const c_void, nonce: u64) -> u64;
    fn hashwx_free(context: *mut c_void);
}

/// Each worker owns its context. It cannot be sent or shared between threads.
pub struct NativeHash {
    context: NonNull<c_void>,
    _thread_local: PhantomData<Rc<()>>,
}

impl NativeHash {
    pub fn new(mode: Mode, seed: &[u8; 32]) -> Result<Self, PowError> {
        // SAFETY: enum discriminants match upstream hashwx_type. No ownership is shared.
        let raw = unsafe {
            hashwx_alloc(match mode {
                Mode::Interpreted => 0,
                Mode::Compiled => 1,
            })
        };
        if raw as usize == usize::MAX {
            return Err(PowError::CompilationUnavailable);
        }
        let context = NonNull::new(raw).ok_or(PowError::Allocation)?;
        let mut instance = Self {
            context,
            _thread_local: PhantomData,
        };
        instance.set_seed(seed);
        Ok(instance)
    }

    pub fn set_seed(&mut self, seed: &[u8; 32]) {
        // SAFETY: context is live, exclusive, and seed has exactly HASHWX_SEED_SIZE bytes.
        unsafe { hashwx_make(self.context.as_ptr(), seed.as_ptr()) };
    }

    pub fn hash(&self, nonce: u64) -> u64 {
        // SAFETY: construction initializes the program and context remains alive.
        unsafe { hashwx_exec(self.context.as_ptr(), nonce) }
    }
}

impl Drop for NativeHash {
    fn drop(&mut self) {
        // SAFETY: this is the sole owner, and the context is freed exactly once.
        unsafe { hashwx_free(self.context.as_ptr()) };
    }
}

pub struct Solver {
    hash: NativeHash,
    digest: Hash32,
    batch: u64,
    threshold: u64,
    challenge_id: uuid::Uuid,
}

impl Solver {
    pub fn new(challenge: &Challenge, mode: Mode) -> Result<Self, PowError> {
        let digest = challenge.digest()?;
        let hash = NativeHash::new(mode, &seed_for(digest, 0))?;
        Ok(Self {
            hash,
            digest,
            batch: 0,
            threshold: challenge.threshold()?,
            challenge_id: challenge.challenge_id,
        })
    }

    pub fn hash(&mut self, nonce: u64) -> u64 {
        let batch = nonce / NONCES_PER_SEED;
        if batch != self.batch {
            self.hash.set_seed(&seed_for(self.digest, batch));
            self.batch = batch;
        }
        self.hash.hash(nonce)
    }

    pub fn attempt(&mut self, nonce: u64) -> Option<Proof> {
        let hash = self.hash(nonce);
        (hash < self.threshold).then_some(Proof {
            challenge_id: self.challenge_id,
            nonce: Word(nonce),
            hash: Word(hash),
        })
    }
}

/// The seed changes every 463 attempts, following upstream's native client-puzzle construction.
pub fn seed_for(digest: Hash32, batch: u64) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(digest.0);
    hash.update(batch.to_be_bytes());
    hash.finalize().into()
}

pub fn verify(challenge: &Challenge, proof: &Proof) -> Result<(), PowError> {
    if proof.challenge_id != challenge.challenge_id || proof.hash.0 >= challenge.threshold()? {
        return Err(PowError::InvalidProof);
    }
    let mut solver = Solver::new(challenge, Mode::Compiled)?;
    if solver.hash(proof.nonce.0) != proof.hash.0 {
        return Err(PowError::InvalidProof);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upstream_vectors_agree_in_interpreter_and_native_compiler() {
        let mut seed1 = [0; 32];
        let text1 = b"This is a test seed for hashwx";
        seed1[..text1.len()].copy_from_slice(text1);
        let mut seed2 = [0; 32];
        let text2 = b"Lorem ipsum dolor sit amet";
        seed2[..text2.len()].copy_from_slice(text2);
        for mode in [Mode::Interpreted, Mode::Compiled] {
            let mut hash = NativeHash::new(mode, &seed1).unwrap();
            assert_eq!(hash.hash(0), 0x973684176f8ee362);
            assert_eq!(hash.hash(123456), 0x401983bb07d69b07);
            hash.set_seed(&seed2);
            assert_eq!(hash.hash(123456), 0x4af38d834a9a8d3d);
            assert_eq!(hash.hash(987654321123456789), 0x6a8a5514432e17a3);
        }
    }
}
