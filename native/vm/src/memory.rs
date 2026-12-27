//! The app's memory, which its threads and the host all have at once.
use wasmtime::SharedMemory;

/// An error of WASI's, by its number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Errno(pub i32);
/// An address that is not the app's.
pub const FAULT: Errno = Errno(21);

#[derive(Clone)]
pub struct Memory(pub SharedMemory);

impl Memory {
    fn at(&self, from: u32, len: usize) -> Result<*mut u8, Errno> {
        let all = self.0.data();
        let end = (from as usize).checked_add(len).ok_or(FAULT)?;
        if end > all.len() { return Err(FAULT) }
        Ok(all.as_ptr().cast_mut().cast::<u8>().wrapping_add(from as usize))
    }

    /// `len` bytes from an address.
    ///
    /// What the app says to read is its caller's own while it is read: no other of its threads writes there. An app that
    /// lied would only spoil what it is given back.
    pub fn read(&self, from: u32, len: usize) -> Result<&[u8], Errno> {
        // SAFETY: within the memory, which never moves nor shrinks; see above for who writes there.
        self.at(from, len).map(|p| unsafe { std::slice::from_raw_parts(p, len) })
    }

    /// The same, to be written.
    #[allow(clippy::mut_from_ref)]
    pub fn room(&self, from: u32, len: usize) -> Result<&mut [u8], Errno> {
        // SAFETY: as in `read`; it is given back before the app goes on.
        self.at(from, len).map(|p| unsafe { std::slice::from_raw_parts_mut(p, len) })
    }

    pub fn write(&self, to: u32, bytes: &[u8]) -> Result<(), Errno> {
        self.room(to, bytes.len())?.copy_from_slice(bytes);
        Ok(())
    }

    pub fn u32(&self, from: u32) -> Result<u32, Errno> { Ok(u32::from_le_bytes(self.read(from, 4)?.try_into().map_err(|_| FAULT)?)) }

    pub fn put_u32(&self, to: u32, v: u32) -> Result<(), Errno> { self.write(to, &v.to_le_bytes()) }

    pub fn text(&self, from: u32, len: u32) -> Result<&str, Errno> { std::str::from_utf8(self.read(from, len as usize)?).map_err(|_| Errno(25)) }
}
