//! Minimal streaming ZIP64 writer (data descriptors, no seeking) so folder downloads can be
//! piped to the client without buffering or temp files. Always emits ZIP64 structures.

use std::io::{self, Read, Write};

struct CountW<W: Write> { inner: W, n: u64 }
impl<W: Write> Write for CountW<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(b)?;
        self.n += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> { self.inner.flush() }
}

struct Cd { name: Vec<u8>, crc: u32, csize: u64, usize: u64, offset: u64, method: u16, time: u16, date: u16, is_dir: bool }

pub struct StreamZip<W: Write> { w: CountW<W>, entries: Vec<Cd> }

pub fn dos_datetime(unix: i64) -> (u16, u16) {
    let days = unix.div_euclid(86400);
    let rem = unix.rem_euclid(86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    let y = (y.clamp(1980, 2107) - 1980) as u16;
    let time = (((rem / 3600) as u16) << 11) | ((((rem % 3600) / 60) as u16) << 5) | (((rem % 60) / 2) as u16);
    let date = (y << 9) | ((m as u16) << 5) | d as u16;
    (time, date)
}

impl<W: Write> StreamZip<W> {
    pub fn new(w: W) -> Self { StreamZip { w: CountW { inner: w, n: 0 }, entries: vec![] } }

    pub fn add_dir(&mut self, name: &str, mtime: i64) -> io::Result<()> {
        let mut name = name.trim_end_matches('/').to_string();
        name.push('/');
        let (time, date) = dos_datetime(mtime);
        let offset = self.w.n;
        let nb = name.as_bytes().to_vec();
        let w = &mut self.w;
        w.write_all(&0x04034b50u32.to_le_bytes())?;
        w.write_all(&20u16.to_le_bytes())?;
        w.write_all(&0x0800u16.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?; // stored
        w.write_all(&time.to_le_bytes())?;
        w.write_all(&date.to_le_bytes())?;
        w.write_all(&[0u8; 12])?; // crc, sizes
        w.write_all(&(nb.len() as u16).to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&nb)?;
        self.entries.push(Cd { name: nb, crc: 0, csize: 0, usize: 0, offset, method: 0, time, date, is_dir: true });
        Ok(())
    }

    pub fn add_file<R: Read>(&mut self, name: &str, mut r: R, mtime: i64, deflate: bool) -> io::Result<()> {
        let (time, date) = dos_datetime(mtime);
        let offset = self.w.n;
        let nb = name.as_bytes().to_vec();
        let method: u16 = if deflate { 8 } else { 0 };
        {
            let w = &mut self.w;
            w.write_all(&0x04034b50u32.to_le_bytes())?;
            w.write_all(&45u16.to_le_bytes())?;
            w.write_all(&0x0808u16.to_le_bytes())?; // data descriptor + UTF-8 names
            w.write_all(&method.to_le_bytes())?;
            w.write_all(&time.to_le_bytes())?;
            w.write_all(&date.to_le_bytes())?;
            w.write_all(&0u32.to_le_bytes())?; // crc (in descriptor)
            w.write_all(&0xFFFFFFFFu32.to_le_bytes())?;
            w.write_all(&0xFFFFFFFFu32.to_le_bytes())?;
            w.write_all(&(nb.len() as u16).to_le_bytes())?;
            w.write_all(&20u16.to_le_bytes())?; // extra len
            w.write_all(&nb)?;
            w.write_all(&1u16.to_le_bytes())?; // zip64 extra
            w.write_all(&16u16.to_le_bytes())?;
            w.write_all(&[0u8; 16])?;
        }
        let start = self.w.n;
        let mut crc = crc32fast::Hasher::new();
        let mut total = 0u64;
        let mut buf = vec![0u8; 128 * 1024];
        if deflate {
            let mut enc = flate2::write::DeflateEncoder::new(&mut self.w, flate2::Compression::new(1));
            loop {
                let n = r.read(&mut buf)?;
                if n == 0 { break; }
                crc.update(&buf[..n]);
                total += n as u64;
                enc.write_all(&buf[..n])?;
            }
            enc.finish()?;
        } else {
            loop {
                let n = r.read(&mut buf)?;
                if n == 0 { break; }
                crc.update(&buf[..n]);
                total += n as u64;
                self.w.write_all(&buf[..n])?;
            }
        }
        let csize = self.w.n - start;
        let crc = crc.finalize();
        let w = &mut self.w;
        w.write_all(&0x08074b50u32.to_le_bytes())?;
        w.write_all(&crc.to_le_bytes())?;
        w.write_all(&csize.to_le_bytes())?;
        w.write_all(&total.to_le_bytes())?;
        self.entries.push(Cd { name: nb, crc, csize, usize: total, offset, method, time, date, is_dir: false });
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<W> {
        let cd_start = self.w.n;
        let entries = std::mem::take(&mut self.entries);
        for e in &entries {
            let w = &mut self.w;
            w.write_all(&0x02014b50u32.to_le_bytes())?;
            w.write_all(&0x032Du16.to_le_bytes())?; // made by: unix, v4.5
            w.write_all(&(if e.is_dir { 20u16 } else { 45u16 }).to_le_bytes())?;
            w.write_all(&(if e.is_dir { 0x0800u16 } else { 0x0808u16 }).to_le_bytes())?;
            w.write_all(&e.method.to_le_bytes())?;
            w.write_all(&e.time.to_le_bytes())?;
            w.write_all(&e.date.to_le_bytes())?;
            w.write_all(&e.crc.to_le_bytes())?;
            w.write_all(&0xFFFFFFFFu32.to_le_bytes())?;
            w.write_all(&0xFFFFFFFFu32.to_le_bytes())?;
            w.write_all(&(e.name.len() as u16).to_le_bytes())?;
            w.write_all(&28u16.to_le_bytes())?; // extra
            w.write_all(&0u16.to_le_bytes())?; // comment
            w.write_all(&0u16.to_le_bytes())?; // disk
            w.write_all(&0u16.to_le_bytes())?; // internal attrs
            let attrs: u32 = if e.is_dir { (0o040755u32 << 16) | 0x10 } else { 0o100644u32 << 16 };
            w.write_all(&attrs.to_le_bytes())?;
            w.write_all(&0xFFFFFFFFu32.to_le_bytes())?;
            w.write_all(&e.name)?;
            w.write_all(&1u16.to_le_bytes())?;
            w.write_all(&24u16.to_le_bytes())?;
            w.write_all(&e.usize.to_le_bytes())?;
            w.write_all(&e.csize.to_le_bytes())?;
            w.write_all(&e.offset.to_le_bytes())?;
        }
        let cd_size = self.w.n - cd_start;
        let zip64_eocd = self.w.n;
        let n = entries.len() as u64;
        let w = &mut self.w;
        w.write_all(&0x06064b50u32.to_le_bytes())?;
        w.write_all(&44u64.to_le_bytes())?;
        w.write_all(&45u16.to_le_bytes())?;
        w.write_all(&45u16.to_le_bytes())?;
        w.write_all(&0u32.to_le_bytes())?;
        w.write_all(&0u32.to_le_bytes())?;
        w.write_all(&n.to_le_bytes())?;
        w.write_all(&n.to_le_bytes())?;
        w.write_all(&cd_size.to_le_bytes())?;
        w.write_all(&cd_start.to_le_bytes())?;
        w.write_all(&0x07064b50u32.to_le_bytes())?;
        w.write_all(&0u32.to_le_bytes())?;
        w.write_all(&zip64_eocd.to_le_bytes())?;
        w.write_all(&1u32.to_le_bytes())?;
        w.write_all(&0x06054b50u32.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&0xFFFFu16.to_le_bytes())?;
        w.write_all(&0xFFFFu16.to_le_bytes())?;
        w.write_all(&0xFFFFFFFFu32.to_le_bytes())?;
        w.write_all(&0xFFFFFFFFu32.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.flush()?;
        Ok(self.w.inner)
    }
}
