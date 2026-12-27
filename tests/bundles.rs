//! Node bundles: patterns, membership, selection persistence, the Bundles
//! panel, and bundle inputs in the CLI, MCP and Python.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn temp_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!(
        "stream-bundles-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.subsec_nanos())
    ));
    std::fs::create_dir_all(&home).expect("create temp home");
    home
}

fn stream(home: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_stream"))
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .output()
        .expect("run stream")
}

fn run_ok(home: &Path, args: &[&str]) -> String {
    let output = stream(home, args);
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(
        output.status.success(),
        "stream {args:?} failed\nstdout: {stdout}\nstderr: {stderr}"
    );
    stdout
}

fn run_err(home: &Path, args: &[&str]) -> String {
    let output = stream(home, args);
    assert!(
        !output.status.success(),
        "stream {args:?} unexpectedly succeeded: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn save_script(home: &Path, name: &str, out: &Path, body: &str) -> String {
    let script = home.join(name);
    let text = format!(
        "import hou\n{}\nhou.hipFile.save({:?})\n",
        body,
        out.display().to_string()
    );
    std::fs::write(&script, text).expect("write python script");
    let script_arg = script.to_str().expect("script path").to_string();
    let out_arg = out.to_str().expect("out path").to_string();
    run_ok(
        home,
        &[
            "hython",
            "--no-startup-scripts",
            &script_arg,
            "--save",
            &out_arg,
        ],
    );
    out_arg
}

/// A scene with two boxes, two grids, a sphere and a noise modifier.
fn fixture(home: &Path) -> PathBuf {
    let out = home.join("fixture.json");
    save_script(
        home,
        "build_fixture.py",
        &out,
        "obj = hou.node('/obj')\n\
         for kind, name in [('Box', 'left_geo'), ('Box', 'right_geo'), ('Grid', 'stage_grid'), ('Grid', 'back_grid'), ('Sphere', 'ball'), ('Noise', 'warp')]: obj.createNode(kind, name)\n",
    );
    assert!(out.is_file(), "fixture scene was not written");
    out
}

fn path_arg(path: &Path) -> String {
    path.to_str().expect("path").to_string()
}

fn escape_path(path: &Path) -> String {
    path_arg(path).replace('\\', "\\\\").replace('"', "\\\"")
}

#[test]
fn cli_bundle_patterns_match_names_types_exclusions_and_explicit_nodes() {
    let home = temp_home("cli-patterns");
    let scene = fixture(&home);
    let scene_arg = path_arg(&scene);

    let out = run_ok(
        &home,
        &[
            "bundle",
            &scene_arg,
            "--add",
            "scenery",
            "--pattern",
            "box*, TYPE:grid, !right_geo, ?all",
            "--nodes",
            "warp",
            "--save",
        ],
    );
    assert!(
        out.contains(
            "saved bundle scenery pattern=\"box*, TYPE:grid, !right_geo, ?all\" nodes=5 [left_geo, stage_grid, back_grid, ball, warp]"
        ),
        "unexpected add output: {out}"
    );

    let by_position = run_ok(&home, &["bundle", &scene_arg, "scenery"]);
    assert_eq!(
        by_position, "left_geo\nstage_grid\nback_grid\nball\nwarp\n",
        "positional bundle lookup should print members"
    );
    let by_members = run_ok(&home, &["bundle", &scene_arg, "--members", "scenery"]);
    assert_eq!(by_members, by_position);

    let listed = run_ok(&home, &["bundle", &scene_arg, "--list"]);
    assert!(
        listed.contains(
            "bundle scenery pattern=\"box*, TYPE:grid, !right_geo, ?all\" members=5 [left_geo, stage_grid, back_grid, ball, warp]"
        ),
        "unexpected list output: {listed}"
    );

    let info = run_ok(&home, &["info", &scene_arg]);
    assert!(
        info.contains(
            "bundle: scenery pattern=\"box*, TYPE:grid, !right_geo, ?all\" members=5 [left_geo, stage_grid, back_grid, ball, warp]"
        ),
        "info should list the bundle: {info}"
    );

    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&scene).unwrap()).unwrap();
    let bundles = json["bundles"].as_array().expect("bundles saved in scene");
    assert_eq!(bundles.len(), 1);
    assert_eq!(bundles[0]["name"], "scenery");
    assert_eq!(bundles[0]["pattern"], "box*, TYPE:grid, !right_geo, ?all");
    assert_eq!(bundles[0]["nodes"], serde_json::json!(["warp"]));

    // Membership follows the scene: add a late grid, drop right_geo and the
    // explicit warp node. The pattern and explicit list both update.
    let edited = home.join("edited.json");
    let edit_script = home.join("edit_scene.py");
    std::fs::write(
        &edit_script,
        "import hou\n\
         hou.node('/obj').createNode('Grid', 'late_grid')\n\
         hou.node('/obj/right_geo').destroy()\n\
         hou.node('/obj/warp').destroy()\n",
    )
    .expect("write edit script");
    let edited_arg = path_arg(&edited);
    let edit_script_arg = path_arg(&edit_script);
    run_ok(
        &home,
        &[
            "hython",
            "--no-startup-scripts",
            "--scene",
            &scene_arg,
            &edit_script_arg,
            "--save",
            &edited_arg,
        ],
    );
    let after = run_ok(&home, &["bundle", &edited_arg, "scenery"]);
    assert_eq!(
        after, "left_geo\nstage_grid\nback_grid\nball\nlate_grid\n",
        "pattern membership should pick up late_grid and explicit nodes should stay dynamic"
    );
    run_ok(
        &home,
        &[
            "bundle",
            &edited_arg,
            "--add",
            "grids",
            "--pattern",
            "type:grid, !back*",
            "--save",
        ],
    );
    assert_eq!(
        run_ok(&home, &["bundle", &edited_arg, "grids"]),
        "stage_grid\nlate_grid\n"
    );

    assert!(run_err(&home, &["bundle", &edited_arg, "nope"]).contains("no bundle named nope"));
    let removed = run_ok(
        &home,
        &["bundle", &edited_arg, "--remove", "grids", "--save"],
    );
    assert!(removed.contains("saved removed bundle grids"), "{removed}");
    assert!(run_err(&home, &["bundle", &edited_arg, "grids"]).contains("no bundle"));
}

#[test]
fn cli_parm_treats_a_bundle_as_one_input() {
    let home = temp_home("cli-parm");
    let scene = fixture(&home);
    let scene_arg = path_arg(&scene);
    run_ok(
        &home,
        &[
            "bundle",
            &scene_arg,
            "--add",
            "grids",
            "--pattern",
            "type:Grid",
            "--save",
        ],
    );

    // A bundle name works where a node name works.
    let out = run_ok(
        &home,
        &[
            "parm", &scene_arg, "--node", "grids", "--set", "Rows=24", "--save",
        ],
    );
    assert_eq!(
        out, "saved stage_grid (Rows = 24)\nsaved back_grid (Rows = 24)\n",
        "unexpected parm output: {out}"
    );
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&scene).unwrap()).unwrap();
    let rows = |title: &str| -> i64 {
        let node = json["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["title"] == title)
            .unwrap();
        node["params"][1]["Int"].as_i64().unwrap()
    };
    assert_eq!(rows("stage_grid"), 24);
    assert_eq!(rows("back_grid"), 24);

    // An explicit --bundle flag also works, and is not saved without --save.
    let out = run_ok(
        &home,
        &["parm", &scene_arg, "--bundle", "grids", "--set", "Rows=18"],
    );
    assert_eq!(
        out,
        "set stage_grid (Rows = 18) (not saved)\nset back_grid (Rows = 18) (not saved)\n"
    );
    let unchanged: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&scene).unwrap()).unwrap();
    let stage = unchanged["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["title"] == "stage_grid")
        .unwrap();
    assert_eq!(stage["params"][1]["Int"], 24);

    let out = run_ok(
        &home,
        &[
            "parm", &scene_arg, "--bundle", "grids", "--set", "Rows=18", "--save",
        ],
    );
    assert_eq!(
        out,
        "saved stage_grid (Rows = 18)\nsaved back_grid (Rows = 18)\n"
    );

    assert!(
        run_err(
            &home,
            &["parm", &scene_arg, "--bundle", "missing", "--set", "Rows=4"]
        )
        .contains("no bundle named missing")
    );
}

fn mcp_call(
    stdin: &mut impl Write,
    stdout: &mut BufReader<std::process::ChildStdout>,
    id: u64,
    name: &str,
    arguments: serde_json::Value,
) -> (String, bool) {
    let request = serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "tools/call",
        "params": {"name": name, "arguments": arguments}
    });
    writeln!(stdin, "{request}").unwrap();
    stdin.flush().unwrap();
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    let response: serde_json::Value =
        serde_json::from_str(&line).unwrap_or_else(|_| panic!("bad MCP response: {line}"));
    let is_error = response["result"]["isError"].as_bool().unwrap_or(false);
    let text = response["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("")
        .to_string();
    (text, is_error)
}

#[test]
fn mcp_bundles_drive_membership_parameters_and_selection_roundtrip() {
    let home = temp_home("mcp");
    let scene = fixture(&home);
    let scene_escaped = escape_path(&scene);

    let mut child = Command::new(env!("CARGO_BIN_EXE_stream"))
        .arg("--mcp")
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut next_id = 1;
    macro_rules! call {
        ($name:expr, $arguments:expr $(,)?) => {{
            let id = next_id;
            next_id += 1;
            mcp_call(&mut stdin, &mut stdout, id, $name, $arguments)
        }};
    }

    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","id":0,"method":"initialize","params":{{"protocolVersion":"2024-11-05","capabilities":{{}},"clientInfo":{{"name":"test","version":"1"}}}}}}"#
    )
    .unwrap();
    stdin.flush().unwrap();
    let mut init = String::new();
    stdout.read_line(&mut init).unwrap();
    assert!(init.contains("\"result\""), "initialize failed: {init}");
    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#
    )
    .unwrap();

    let (text, error) = call!("stream_open", serde_json::json!({"path": path_arg(&scene)}));
    assert!(!error, "open failed: {text}");

    let (text, error) = call!(
        "stream_set_bundle",
        serde_json::json!({"name": "grids", "pattern": "type:Grid"}),
    );
    assert!(!error, "{text}");
    assert_eq!(text, "bundle grids: 2 nodes [stage_grid, back_grid]");

    let (text, error) = call!(
        "stream_add_bundle",
        serde_json::json!({"name": "mixed", "pattern": "box*", "nodes": ["warp", "missing"]}),
    );
    assert!(!error, "{text}");
    assert!(text.contains("left_geo, right_geo, warp"), "{text}");

    let (text, error) = call!(
        "stream_add_node",
        serde_json::json!({"kind": "Grid", "title": "late_grid"}),
    );
    assert!(!error, "{text}");

    // New grid joins the pattern bundle at once.
    let (text, error) = call!(
        "stream_bundle_members",
        serde_json::json!({"name": "grids"}),
    );
    assert!(!error, "{text}");
    assert_eq!(text, "stage_grid\nback_grid\nlate_grid");

    let (text, error) = call!("stream_bundle", serde_json::json!({"name": "mixed"}));
    assert!(!error, "{text}");
    assert_eq!(text, "left_geo\nright_geo\nwarp");

    let (text, error) = call!("stream_list_bundles", serde_json::json!({}));
    assert!(!error, "{text}");
    assert!(
        text.contains("grids pattern=\"type:Grid\" members=[stage_grid, back_grid, late_grid]"),
        "{text}"
    );
    assert!(
        text.contains("mixed pattern=\"box*\" members=[left_geo, right_geo, warp]"),
        "{text}"
    );

    // A bundle as the node input to stream_set_parm sets every member.
    let (text, error) = call!(
        "stream_set_parm",
        serde_json::json!({"node": "grids", "name": "Rows", "value": "26"}),
    );
    assert!(!error, "{text}");
    assert_eq!(text, "set 3 nodes: stage_grid, back_grid, late_grid");

    let (text, error) = call!("stream_select_bundle", serde_json::json!({"name": "grids"}));
    assert!(!error, "{text}");
    assert_eq!(text, "selected 3 nodes: stage_grid, back_grid, late_grid");
    let (text, error) = call!("stream_selection", serde_json::json!({}));
    assert!(!error, "{text}");
    assert_eq!(text, "stage_grid\nback_grid\nlate_grid");

    // Save, reopen, and check selection, params and bundles survive.
    let (text, error) = call!("stream_save", serde_json::json!({}));
    assert!(!error, "{text}");
    assert!(text.contains("wrote"), "{text}");
    let (text, error) = call!("stream_open", serde_json::json!({"path": path_arg(&scene)}));
    assert!(!error, "{text}");
    let (text, error) = call!("stream_selection", serde_json::json!({}));
    assert!(!error, "{text}");
    assert_eq!(
        text, "stage_grid\nback_grid\nlate_grid",
        "selection should survive save and load"
    );
    let (text, error) = call!(
        "stream_bundle_members",
        serde_json::json!({"name": "grids"}),
    );
    assert!(!error, "{text}");
    assert_eq!(text, "stage_grid\nback_grid\nlate_grid");

    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&scene).unwrap()).unwrap();
    assert_eq!(saved["selection"], serde_json::json!([2, 3, 6]));
    for title in ["stage_grid", "back_grid", "late_grid"] {
        let node = saved["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["title"] == title)
            .unwrap();
        assert_eq!(node["params"][1]["Int"], 26, "{title} Rows");
    }
    let left = saved["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["title"] == "left_geo")
        .unwrap();
    assert_eq!(left["params"][1]["Int"], 1, "box divisions stay untouched");

    // Destroy removes the bundle and rejects later lookups.
    let (text, error) = call!(
        "stream_destroy_bundle",
        serde_json::json!({"name": "mixed"}),
    );
    assert!(!error, "{text}");
    assert!(text.contains("removed bundle mixed"), "{text}");
    let (text, error) = call!(
        "stream_bundle_members",
        serde_json::json!({"name": "mixed"}),
    );
    assert!(error, "destroyed bundle should be gone: {text}");
    let (text, error) = call!(
        "stream_bundle_members",
        serde_json::json!({"name": "grids"}),
    );
    assert!(!error, "{text}");
    assert_eq!(text, "stage_grid\nback_grid\nlate_grid");

    let _ = child.kill();
}

#[test]
fn python_node_bundle_reads_options_and_edits_membership() {
    let home = temp_home("python");
    let scene = fixture(&home);
    let scene_arg = path_arg(&scene);
    run_ok(
        &home,
        &[
            "bundle",
            &scene_arg,
            "--add",
            "grids",
            "--pattern",
            "type:Grid",
            "--save",
        ],
    );

    let out = home.join("edited.json");
    let script = home.join("bundles.py");
    std::fs::write(
        &script,
        "import hou\n\
         assert hou.nodeBundle('missing') is None\n\
         b = hou.nodeBundle('grids')\n\
         assert b is not None and b.name() == 'grids'\n\
         print('members', [n.name() for n in b.nodes()], b.nodePaths(), b.pattern())\n\
         print('contains', b.contains(hou.node('/obj/stage_grid')), hou.node('/obj/ball') in b, b.contains('back_grid'))\n\
         assert b.contains('stage_grid') and not b.contains('ball')\n\
         b.addNode(hou.node('/obj/ball'))\n\
         assert b.contains('ball')\n\
         b.removeNode(hou.node('/obj/stage_grid'))\n\
         print('after', [n.name() for n in b.nodes()])\n\
         assert [n.name() for n in b.nodes()] == ['back_grid', 'ball']\n\
         boxes = hou.addNodeBundle('boxes')\n\
         boxes.setPattern('box*')\n\
         boxes.addNode('warp')\n\
         assert [n.name() for n in boxes.nodes()] == ['left_geo', 'right_geo', 'warp']\n\
         hou.node('/obj').createNode('Grid', 'py_grid')\n\
         pattern_only = hou.addNodeBundle('pattern_only')\n\
         pattern_only.setPattern('type:Grid')\n\
         assert [n.name() for n in pattern_only.nodes()] == ['stage_grid', 'back_grid', 'py_grid']\n\
         print('bundles', sorted(x.name() for x in hou.nodeBundles()))\n\
         temp = hou.addNodeBundle('temp')\n\
         temp.destroy()\n\
         assert hou.nodeBundle('temp') is None\n",
    )
    .expect("write python bundle script");
    let script_arg = path_arg(&script);
    let out_arg = path_arg(&out);
    let stdout = run_ok(
        &home,
        &[
            "hython",
            "--no-startup-scripts",
            "--scene",
            &scene_arg,
            &script_arg,
            "--save",
            &out_arg,
        ],
    );
    assert!(
        stdout.contains(
            "members ['stage_grid', 'back_grid'] ('/obj/stage_grid', '/obj/back_grid') type:Grid"
        ),
        "unexpected python output: {stdout}"
    );
    assert!(
        stdout.contains("contains True False True"),
        "unexpected membership output: {stdout}"
    );
    assert!(stdout.contains("after ['back_grid', 'ball']"), "{stdout}");
    assert!(
        stdout.contains("bundles ['boxes', 'grids', 'pattern_only']"),
        "{stdout}"
    );

    // The Python edits are written back to the scene.
    assert_eq!(
        run_ok(&home, &["bundle", &out_arg, "grids"]),
        "back_grid\nball\npy_grid\n"
    );
    assert_eq!(
        run_ok(&home, &["bundle", &out_arg, "boxes"]),
        "left_geo\nright_geo\nwarp\n"
    );
    assert_eq!(
        run_ok(&home, &["bundle", &out_arg, "pattern_only"]),
        "stage_grid\nback_grid\npy_grid\n"
    );
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    let grid_bundle = saved["bundles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|bundle| bundle["name"] == "grids")
        .unwrap();
    assert_eq!(grid_bundle["nodes"], serde_json::json!(["ball"]));
    assert!(
        grid_bundle["pattern"]
            .as_str()
            .unwrap()
            .contains("!stage_grid")
    );
}

#[test]
fn selection_state_roundtrips_through_scene_json_and_info() {
    let home = temp_home("selection");
    let scene = fixture(&home);
    let text = std::fs::read_to_string(&scene).unwrap();
    let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
    json["selection"] = serde_json::json!([0, 3]);
    std::fs::write(&scene, serde_json::to_string(&json).unwrap()).unwrap();
    let info = run_ok(&home, &["info", &path_arg(&scene)]);
    assert!(info.contains("selection: [left_geo, back_grid]"), "{info}");

    // A bundle edit saves the selection that was loaded with the scene.
    run_ok(
        &home,
        &[
            "bundle",
            &path_arg(&scene),
            "--add",
            "picked",
            "--nodes",
            "ball",
            "--save",
        ],
    );
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&scene).unwrap()).unwrap();
    assert_eq!(saved["selection"], serde_json::json!([0, 3]));
}

#[test]
fn bundles_panel_renders_in_the_ui_shot() {
    let home = temp_home("panel");
    let png = home.join("bundles.png");
    let png_arg = path_arg(&png);
    run_ok(
        &home,
        &["--ui-shot", "bundles", &png_arg, "--size", "1440x900"],
    );
    let bytes = std::fs::read(&png).expect("bundles panel screenshot");
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "not a PNG");
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    assert_eq!((width, height), (1440, 900));
}
