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

/// Build the payload of a `Contents.gz` section: a four-byte little-endian
/// length followed by a cpio odc archive of `(entry name, bytes)`.
pub fn contents_archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let cpio = cpio_odc(entries);
    let mut out = Vec::with_capacity(4 + cpio.len());
    out.extend_from_slice(&(cpio.len() as u32).to_le_bytes());
    out.extend_from_slice(&cpio);
    out
}

/// Gzip-compressed `Contents` payload, as stored in the `Contents.gz` section.
pub fn contents_gz(entries: &[(&str, &[u8])]) -> Vec<u8> {
    gzip(&contents_archive(entries))
}

/// The DialogScript used by the reader, operator and UI tests: floats, ints,
/// toggles, menus, a string, a vector, a ramp, callbacks, a dynamic menu, a
/// baseparm, two tabs and a collapsible group.
pub fn sample_dialog() -> &'static str {
    r#"# Dialog script for fixture_op automatically generated
{
    name	fixture::sop::1.0
    script	fixture::sop
    label	"Fixture Operator"

    help {
	""
    }

    inputlabel	1	"Geometry Input"
    inputlabel	2	"Sub-Network Input #2"
    outputlabel	1	"Geometry Output"

    parm {
        name    "width"
        label   "Width"
        type    float
        default { "2.5" }
        range   { 0.5 10 }
    }
    parm {
        name    "count"
        label   "Count"
        type    integer
        default { "4" }
        range   { 0! 16! }
    }
    parm {
        name    "enabled"
        label   "Enabled"
        type    toggle
        default { "on" }
    }
    parm {
        name    "mode"
        label   "Mode"
        type    ordinal
        default { "accurate" }
        menu {
            "fast"     "Fast"
            "accurate" "Accurate"
            "custom"   "Custom"
        }
    }
    parm {
        name    "quality"
        label   "Quality"
        type    integer
        default { "0" }
        menu {
            "0" "Draft"
            "1" "Final"
        }
    }
    parm {
        name    "prefix"
        label   "Prefix"
        type    string
        default { "noise" }
    }
    parm {
        name    "offset"
        label   "Offset"
        type    vector
        size    3
        default { "0" "1" "0.5" }
        range   { -2 2 }
    }
    parm {
        name    "profile"
        label   "Profile"
        type    ramp_flt
        default { "0" "0" "1" "1" }
    }
    parm {
        name    "notes"
        label   "Notes"
        type    string
        default { "hello" }
        parmtag { "script_callback" "kwargs['node'].hdaModule().on_notes(kwargs)" }
        parmtag { "script_callback_language" "python" }
    }
    group {
        name    "shape_tab"
        label   "Shape"
        parm {
            name    "direction"
            label   "Direction"
            type    string
            default { "up" }
            menutoggle {
                [ "opmenu -l direction" ]
            }
        }
        groupcollapsible {
            name    "extra"
            label   "Extra"
            parm {
                name    "amount"
                label   "Amount"
                type    float
                default { "1" }
                range   { 0 5 }
            }
            parm {
                name    "gain"
                label   "Gain"
                type    float
                default { "1" }
                range   { 0! 4 }
                parmtag { "script_callback" "kwargs['node'].hdaModule().on_gain_changed(kwargs)" }
                parmtag { "script_callback_language" "python" }
            }
        }
    }
    parm {
        name    "legacy"
        label   "Legacy Field"
        baseparm
        export none
    }
}
"#
}

/// Python module section of the trial asset.
pub fn trial_module() -> &'static str {
    r#"def clamp(value, low, high):
    return max(low, min(high, value))

def bump(node):
    twist = node.parm("twist")
    if twist is not None:
        twist.set(clamp(twist.eval() + 0.25, 0.0, 4.0))

def reset_twist(node):
    twist = node.parm("twist")
    if twist is not None:
        twist.set(1.5)
"#
}

/// DialogScript of the trial asset: floats, an int, a toggle, a menu, a
/// vector, a ramp, a button with a Python callback, a second tab and three
/// promoted parameters.
pub fn trial_dialog() -> &'static str {
    r#"# Dialog script for the Stream trial add-on
{
    name	stream::trial::1.0
    script	stream::trial
    label	"Trial Operator"

    help {
	"Stream trial add-on operator."
    }

    inputlabel	1	"Geometry Input"
    outputlabel	1	"Geometry Output"

    parm {
        name    "amount"
        label   "Amount"
        type    float
        default { "0.75" }
        range   { 0 1 }
    }
    parm {
        name    "segments"
        label   "Segments"
        type    integer
        default { "24" }
        range   { 1! 64! }
    }
    parm {
        name    "enabled"
        label   "Enabled"
        type    toggle
        default { "on" }
    }
    parm {
        name    "direction"
        label   "Direction"
        type    ordinal
        default { "drop" }
        menu {
            "drop"  "Drop Down"
            "grow"  "Grow Out"
            "swirl" "Swirl"
        }
    }
    parm {
        name    "twist"
        label   "Twist"
        type    float
        default { "1.5" }
        range   { 0 4 }
        parmtag { "script_callback" "kwargs['node'].hdaModule().bump(kwargs['node'])" }
        parmtag { "script_callback_language" "python" }
    }
    parm {
        name    "offset"
        label   "Offset"
        type    vector
        size    3
        default { "0" "0.25" "0" }
        range   { -2 2 }
    }
    parm {
        name    "label"
        label   "Group Name"
        type    string
        default { "trial" }
    }
    parm {
        name    "profile"
        label   "Falloff"
        type    ramp_flt
        default { "0" "0" "0.5" "1" "1" "0" }
    }
    parm {
        name    "reset"
        label   "Reset Twist"
        type    button
        parmtag { "script_callback" "kwargs['node'].hdaModule().reset_twist(kwargs['node'])" }
        parmtag { "script_callback_language" "python" }
    }
    group {
        name    "advanced"
        label   "Advanced"
        parm {
            name    "jitter"
            label   "Jitter"
            type    float
            default { "0.1" }
            range   { 0 1 }
        }
        parm {
            name    "seed"
            label   "Seed"
            type    integer
            default { "7" }
            range   { 0 1000 }
        }
    }
}
"#
}

/// A complete, real `.hda` (INDX index with a nested operator archive and a
/// gzip/cpio `Contents.gz` section): the trial asset a user can install with
/// `stream addons install examples/addons/stream_trial.hda`.
pub fn trial_hda() -> Vec<u8> {
    let contents = contents_gz(&[
        ("node_type", b"Sop\n"),
        ("hdaroot.init", b"type = stream::trial::1.0\nmatchesdef = 0\n"),
        (
            "hdaroot.def",
            b"sopflags sopflags = \noutputsNamed3\n{\n0 \"output1\"\n}\ninputsNamed3\n{\n0 \tnull1 0 1 \"input1\"\n}\n",
        ),
        (
            "hdaroot/settle.chn",
            b"channel amount {\n  segment { length = 0 value = 1 0.75 expr = ch(\\\"../amount\\\") }\n}\nchannel segments {\n  segment { length = 0 value = 1 24 expr = ch(\\\"../segments\\\") }\n}\nchannel twist {\n  segment { length = 0 value = 1 1.5 expr = ch(\\\"../twist\\\") }\n}\n",
        ),
        ("hdaroot/settle.parm", b"{\nversion 0.8\ngroup\t[ 0 locks=0 ]\t( \"\" )\n}\n"),
    ]);
    let inner = indx(&[
        ("DialogScript", trial_dialog().as_bytes()),
        ("Contents.gz", &contents),
        ("PythonModule", trial_module().as_bytes()),
        (
            "OnCreated",
            b"kwargs['node'].setColor(hou.Color((0.28, 0.52, 0.86)))\n",
        ),
        (
            "OnInputChanged",
            b"# Called when the input geometry changes; the trial operator has nothing to update.\n",
        ),
        ("Help", b"Stream trial add-on operator.\n"),
    ]);
    indx(&[("Sop/stream_trial", &inner)])
}

#[cfg(test)]
mod trial_tests {
    use super::*;

    /// Regenerate `examples/addons/stream_trial.hda` after changing the trial
    /// operator: `cargo test --locked write_trial_example -- --ignored`.
    #[test]
    #[ignore]
    fn write_trial_example() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("examples/addons/stream_trial.hda");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, trial_hda()).unwrap();
    }

    #[test]
    fn trial_hda_matches_the_committed_example() {
        let example = include_bytes!("../../examples/addons/stream_trial.hda");
        assert_eq!(example.as_slice(), trial_hda().as_slice());
    }
}
