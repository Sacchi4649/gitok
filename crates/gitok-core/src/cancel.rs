//! Permintaan berhenti untuk proses git yang sedang berjalan.

use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

const OPEN: u8 = 0;
const REQUESTED: u8 = 1;
const CLOSED: u8 = 2;

/// Dipegang bersama oleh yang menjalankan tindakan dan yang bisa membatalkannya.
///
/// Sebagian tindakan hanya aman dihentikan di awal: pull, misalnya, tidak boleh
/// berhenti saat git sedang mengganti file. Sesudah titik itu permintaan
/// ditolak, bukan diabaikan diam-diam.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicU8>);

impl Cancel {
    /// Minta berhenti. `false` bila sudah terlambat.
    pub fn request(&self) -> bool {
        match self
            .0
            .compare_exchange(OPEN, REQUESTED, Ordering::SeqCst, Ordering::SeqCst)
        {
            Ok(_) => true,
            Err(state) => state == REQUESTED,
        }
    }

    /// Masih ada gunanya diminta berhenti.
    pub fn is_open(&self) -> bool {
        self.0.load(Ordering::SeqCst) == OPEN
    }

    pub fn is_requested(&self) -> bool {
        self.0.load(Ordering::SeqCst) == REQUESTED
    }

    /// Mulai sekarang tidak bisa dihentikan. `false` bila sudah telanjur diminta.
    pub(crate) fn close(&self) -> bool {
        self.0
            .compare_exchange(OPEN, CLOSED, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_and_the_point_of_no_return_exclude_each_other() {
        let cancel = Cancel::default();
        assert!(cancel.is_open() && !cancel.is_requested());
        assert!(cancel.request() && cancel.request() && cancel.is_requested());
        assert!(!cancel.close());

        let cancel = Cancel::default();
        assert!(cancel.close());
        assert!(!cancel.request() && !cancel.is_requested() && !cancel.is_open());
    }
}
