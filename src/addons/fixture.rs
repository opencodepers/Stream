//! Builders for small test archives. Tests build the `.hda` bytes themselves
//! instead of checking in a binary fixture.

/// Build an `INDX` index archive from `(name, bytes)` entries.
pub fn indx(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut table = Vec::new();
    let mut data = Vec::new();
    for (name, payload) in entries {
        table.extend_from_slice(&(name.len() as u32).to_be_bytes());
        table.extend_from_slice(name.as_bytes());
        table.extend_from_slice(&(data.len() as u32).to_be_bytes());
        table.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        table.extend_from_slice(&1_700_000_000u32.to_be_bytes());
        data.extend_from_slice(payload);
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"INDX");
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_be_bytes());
    out.extend_from_slice(&table);
    out.extend_from_slice(&data);
    out
}

/// Gzip-compress bytes with Stream's own gzip writer.
pub fn gzip(bytes: &[u8]) -> Vec<u8> {
    crate::bgeo::gzip_compress(bytes)
}

/// Build a cpio odc (`070707`) archive from `(name, bytes)` entries, with a
/// `TRAILER!!!` entry.
pub fn cpio_odc(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut push = |name: &str, body: &[u8]| {
        out.extend_from_slice(b"070707");
        out.extend_from_slice(b"000000"); // dev
        out.extend_from_slice(b"000001"); // ino
        out.extend_from_slice(b"100644"); // mode
        out.extend_from_slice(b"000000"); // uid
        out.extend_from_slice(b"000000"); // gid
        out.extend_from_slice(b"000001"); // nlink
        out.extend_from_slice(b"000000"); // rdev
        out.extend_from_slice(format!("{:011o}", 1_700_000_000u64).as_bytes());
        out.extend_from_slice(format!("{:06o}", name.len() + 1).as_bytes());
        out.extend_from_slice(format!("{:011o}", body.len()).as_bytes());
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        out.extend_from_slice(body);
    };
    for (name, body) in entries {
        push(name, body);
    }
    push("TRAILER!!!", b"");
    out
}

/// Build a cpio newc (`070701`) archive from `(name, bytes)` entries, with a
/// `TRAILER!!!` entry.
pub fn cpio_newc(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut push = |name: &str, body: &[u8]| {
        let namesize = name.len() + 1;
        let mut header = String::from("070701");
        for value in [
            1,        // ino
            0o100644, // mode
            0,        // uid
            0,        // gid
            1,        // nlink
            1_700_000_000,
            body.len(),
            0,
            0,
            0,
            0,
            namesize,
            0,
        ] {
            header.push_str(&format!("{value:08x}"));
        }
        out.extend_from_slice(header.as_bytes());
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        while out.len() % 4 != 0 {
            out.push(0);
        }
        out.extend_from_slice(body);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    };
    for (name, body) in entries {
        push(name, body);
    }
    push("TRAILER!!!", b"");
    out
}
