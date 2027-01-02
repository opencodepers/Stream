//! Browser entry point: mount the Stream app on the page canvas, open files
//! with the browser file picker and save files as browser downloads.

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

thread_local! {
    static RUNNER: RefCell<Option<eframe::WebRunner>> = const { RefCell::new(None) };
    static PICKED: RefCell<Vec<(PickedFile, String, String)>> = const { RefCell::new(Vec::new()) };
    static REPAINT: RefCell<Option<egui::Context>> = const { RefCell::new(None) };
    static SHARP_LOOP: RefCell<Option<Rc<RefCell<Option<Closure<dyn FnMut()>>>>>> =
        const { RefCell::new(None) };
}

/// Keep the canvas backing store at the physical pixel size of its CSS box.
///
/// eframe sizes the canvas from the ResizeObserver device pixel content box.
/// When that reports CSS pixels (some browsers and zoom levels do), the canvas
/// stays at CSS resolution while the browser stretches it over the physical
/// pixels of the window: the UI and the 3D viewport look pixelated at 125 %,
/// 150 % and other non-100 % zoom levels. On a correctly sized canvas this is
/// two integer compares per frame; when the size is wrong it fixes the
/// backing store and asks egui to repaint so the surface is reconfigured at
/// the new size.
fn keep_canvas_sharp(canvas: web_sys::HtmlCanvasElement, ctx: egui::Context) {
    SHARP_LOOP.with(|slot| {
        if slot.borrow().is_some() {
            return;
        }
        let holder: Rc<RefCell<Option<Closure<dyn FnMut()>>>> = Rc::new(RefCell::new(None));
        let next = Rc::clone(&holder);
        let closure = Closure::<dyn FnMut()>::new(move || {
            let dpr = web_sys::window()
                .map(|window| window.device_pixel_ratio())
                .unwrap_or(1.0);
            let dpr = if dpr > 0.0 && dpr.is_finite() {
                dpr
            } else {
                1.0
            };
            let rect = canvas.get_bounding_client_rect();
            let width = ((rect.width() * dpr).round() as u32).max(1);
            let height = ((rect.height() * dpr).round() as u32).max(1);
            if canvas.width() != width || canvas.height() != height {
                canvas.set_width(width);
                canvas.set_height(height);
                ctx.request_repaint();
            }
            let repeat = next.borrow();
            if let (Some(closure), Some(window)) = (repeat.as_ref(), web_sys::window()) {
                let _ = window.request_animation_frame(closure.as_ref().unchecked_ref());
            }
        });
        *holder.borrow_mut() = Some(closure);
        if let (Some(closure), Some(window)) = (holder.borrow().as_ref(), web_sys::window()) {
            let _ = window.request_animation_frame(closure.as_ref().unchecked_ref());
        }
        *slot.borrow_mut() = Some(holder);
    });
}

#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    let window = web_sys::window().ok_or("no window")?;
    let document = window.document().ok_or("no document")?;
    let canvas = document
        .get_element_by_id("stream-canvas")
        .ok_or("the page has no #stream-canvas element")?
        .dyn_into::<web_sys::HtmlCanvasElement>()?;

    let runner = eframe::WebRunner::new();
    RUNNER.with(|slot| *slot.borrow_mut() = Some(runner.clone()));
    let watched_canvas = canvas.clone();

    wasm_bindgen_futures::spawn_local(async move {
        let mut options = eframe::WebOptions::default();
        // Use wgpu's WebGL2 backend in the browser. Leave WebGPU out so the
        // build runs on every WebGL2 browser.
        if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup
        {
            setup.instance_descriptor.backends = eframe::egui_wgpu::wgpu::Backends::GL;
        }
        let result = runner
            .start(
                canvas,
                options,
                Box::new(move |cc| {
                    REPAINT.with(|slot| *slot.borrow_mut() = Some(cc.egui_ctx.clone()));
                    // Settings live in localStorage in the browser build; load
                    // them before the first frame so the theme starts right.
                    crate::settings::load_startup();
                    let mut app = crate::app::App::new(cc, None, None);
                    // `?pane=workbench` opens the component workbench alone,
                    // `?pane=settings` opens the Settings screen alone and
                    // `?pane=addons` opens the Add-ons pane alone, the same
                    // views as the `workbench`, `settings` and `addons` docs
                    // shots; `?pane=vop` and `?pane=vop-vex` open the VOP
                    // network scene with the compiled VEX panel closed or open.
                    let search = window
                        .location()
                        .search()
                        .map(|query| query.to_string())
                        .unwrap_or_default();
                    if search.contains("pane=workbench") {
                        app.open_workbench();
                    } else if search.contains("pane=settings") {
                        app.open_settings();
                    } else if search.contains("pane=addons") {
                        app.open_addons();
                    } else if search.contains("pane=data-depth")
                        || search.contains("pane=group-expr")
                        || search.contains("pane=loops")
                        || search.contains("pane=data-flow")
                        || search.contains("pane=help-recipes")
                    {
                        // The v0.10.0 docs scenes open straight from the URL.
                        let scene = if search.contains("pane=data-depth") {
                            "data-depth"
                        } else if search.contains("pane=group-expr") {
                            "group-expr"
                        } else if search.contains("pane=loops") {
                            "loops"
                        } else if search.contains("pane=data-flow") {
                            "data-flow"
                        } else {
                            "help-recipes"
                        };
                        app = crate::app::App::docs(scene).unwrap_or(app);
                    } else if search.contains("pane=fracture") {
                        // `?pane=fracture` opens the Voronoi fracture docs
                        // scene: packed cells, glue constraints and RBD Solve.
                        app = crate::app::App::docs("fracture").unwrap_or(app);
                    } else if search.contains("pane=vellum-cloth") {
                        // `?pane=vellum-cloth` opens the Vellum cloth docs
                        // scene: a stitched seam that tears under its own weight.
                        app = crate::app::App::docs("vellum-cloth").unwrap_or(app);
                    } else if search.contains("pane=flip-fluid") {
                        // `?pane=flip-fluid` opens the FLIP fluid docs scene:
                        // a particle fluid, its narrow-band surface and cache.
                        app = crate::app::App::docs("flip-fluid").unwrap_or(app);
                    } else if search.contains("pane=pyro-fire") {
                        // `?pane=pyro-fire` opens the sparse Pyro docs scene:
                        // smoke and fire volumes shaded by Volume Visualize.
                        app = crate::app::App::docs("pyro-fire").unwrap_or(app);
                    } else if search.contains("pane=ocean-waves") {
                        // `?pane=ocean-waves` opens the Ocean docs scene: a storm
                        // spectrum driving a FLIP water surface with fold foam.
                        app = crate::app::App::docs("ocean-waves").unwrap_or(app);
                    } else if search.contains("pane=remesh-modes") {
                        // `?pane=remesh-modes` opens the Remesh docs scene: one
                        // torus remeshed by voxel, decimate and isotropic modes.
                        app = crate::app::App::docs("remesh-modes").unwrap_or(app);
                    } else if search.contains("pane=remesh-quad") {
                        // `?pane=remesh-quad` opens the all-quad remesh docs
                        // scene: a symmetric organic quad torus and a crisp box.
                        app = crate::app::App::docs("remesh-quad").unwrap_or(app);
                    } else if search.contains("pane=vdb-volume") {
                        // `?pane=vdb-volume` opens the VDB docs scene: a torus
                        // level set smoothed and drawn with slice planes.
                        app = crate::app::App::docs("vdb-volume").unwrap_or(app);
                    } else if search.contains("pane=nurbs-surfaces") {
                        // `?pane=nurbs-surfaces` opens the NURBS and Bezier
                        // surfaces scene: a revolved vase, a NURBS dome and a
                        // Bezier patch converted to polygons.
                        app = crate::app::App::docs("nurbs-surfaces").unwrap_or(app);
                    } else if search.contains("pane=curve-query") {
                        // `?pane=curve-query` opens the curve and surface query
                        // scene: curvature colours, intersections and UV eval.
                        app = crate::app::App::docs("curve-query").unwrap_or(app);
                    } else if search.contains("pane=metaballs") {
                        // `?pane=metaballs` opens the metaball docs scene: five
                        // blended primitive shapes cut by a negative cutter.
                        app = crate::app::App::docs("metaballs").unwrap_or(app);
                    } else if search.contains("pane=rigging-pose") {
                        // `?pane=rigging-pose` opens the KineFX pose scene: a
                        // captured box bent by FK and IK with rig handles.
                        app = crate::app::App::docs("rigging-pose").unwrap_or(app);
                    } else if search.contains("pane=rigging-apex") {
                        // `?pane=rigging-apex` opens the APEX canvas scene.
                        app = crate::app::App::docs("rigging-apex").unwrap_or(app);
                    } else if search.contains("pane=mpm-softbody") {
                        // `?pane=mpm-softbody` opens the MPM soft-body docs
                        // scene: snow, sand and mud piles settling on the floor.
                        app = crate::app::App::docs("mpm-softbody").unwrap_or(app);
                    } else if search.contains("pane=fem-softbody") {
                        // `?pane=fem-softbody` opens the FEM soft-body docs
                        // scene: Jelly and Soft blocks deforming on impact.
                        app = crate::app::App::docs("fem-softbody").unwrap_or(app);
                    } else if search.contains("pane=fur-groom") {
                        // `?pane=fur-groom` opens the batch 18 grooming scene:
                        // four fur balls showing the base groom, comb, brush
                        // and the clumped, skinned final groom side by side.
                        app = crate::app::App::docs("fur-groom").unwrap_or(app);
                    } else if search.contains("pane=hair-groom") {
                        // `?pane=hair-groom` opens the grooming docs scene: a
                        // fur ball grown, combed and clumped with shaded strands.
                        app = crate::app::App::docs("hair-groom").unwrap_or(app);
                    } else if search.contains("pane=geometry-model") {
                        // `?pane=geometry-model` opens the data model scene:
                        // typed attributes on every class and first-class groups.
                        app = crate::app::App::docs("geometry-model").unwrap_or(app);
                    } else if search.contains("pane=attribute-tools") {
                        // `?pane=attribute-tools` opens the attribute finishing
                        // scene: composite, fade, transfer by UV and frame offset.
                        app = crate::app::App::docs("attribute-tools").unwrap_or(app);
                    } else if search.contains("pane=heightfield-sculpt") {
                        // `?pane=heightfield-sculpt` opens the heightfield sculpt
                        // docs scene: a layered terrain with the Sculpt tool live.
                        app = crate::app::App::docs("heightfield-sculpt").unwrap_or(app);
                    } else if search.contains("pane=spline-draw")
                        || search.contains("pane=spline-preview")
                        || search.contains("pane=spline-frozen")
                        || search.contains("pane=curve-tools")
                        || search.contains("pane=subdivision-cage")
                        || search.contains("pane=subdivision-smooth")
                    {
                        // The batch 12 docs scenes open straight from the URL.
                        let scene = if search.contains("pane=spline-draw") {
                            "spline-draw"
                        } else if search.contains("pane=spline-preview") {
                            "spline-preview"
                        } else if search.contains("pane=spline-frozen") {
                            "spline-frozen"
                        } else if search.contains("pane=curve-tools") {
                            "curve-tools"
                        } else if search.contains("pane=subdivision-cage") {
                            "subdivision-cage"
                        } else {
                            "subdivision-smooth"
                        };
                        app = crate::app::App::docs(scene).unwrap_or(app);
                    } else if search.contains("pane=poly-tools") {
                        // `?pane=poly-tools` opens the polygon modelling docs
                        // scene: PolyExtrude, PolyBevel and the PolyCut plane
                        // gizmo, the same view as the desktop shots.
                        app = crate::app::App::docs("poly-tools").unwrap_or(app);
                    } else if search.contains("pane=uv-distortion") {
                        // `?pane=uv-distortion` opens the UV docs scene with the
                        // UV pane on its distortion heat map.
                        app = crate::app::App::docs("uv-distortion").unwrap_or(app);
                        cc.egui_ctx.data_mut(|data| {
                            data.insert_temp(egui::Id::new("stream-uv-view-mode"), 2usize);
                        });
                    } else if search.contains("pane=uv-tools") {
                        // `?pane=uv-tools` opens the same UV scene on the island
                        // shading mode.
                        app = crate::app::App::docs("uv-tools").unwrap_or(app);
                        cc.egui_ctx.data_mut(|data| {
                            data.insert_temp(egui::Id::new("stream-uv-view-mode"), 1usize);
                        });
                    } else if search.contains("pane=attributes") {
                        // `?pane=attributes` opens the Attribute Visualise docs
                        // scene: noise height painted through the Heat ramp
                        // with the legend in the Scene View.
                        app = crate::app::App::docs("attributes").unwrap_or(app);
                    } else if search.contains("pane=attribute-ops") {
                        // `?pane=attribute-ops` opens the attribute SOP docs
                        // scene with Geometry Detail and the selected Remap.
                        app = crate::app::App::docs("attribute-ops").unwrap_or(app);
                    } else if search.contains("pane=uv-unwrap") {
                        // `?pane=uv-unwrap` opens the geodesic sphere unwrap
                        // and box projection scene on the island UV view.
                        app = crate::app::App::docs("uv-unwrap").unwrap_or(app);
                        cc.egui_ctx.data_mut(|data| {
                            data.insert_temp(egui::Id::new("stream-uv-view-mode"), 1usize);
                        });
                    } else if search.contains("pane=uv-noise") {
                        // `?pane=uv-noise` opens the UV Noise docs scene.
                        app = crate::app::App::docs("uv-noise").unwrap_or(app);
                    } else if search.contains("pane=groups") {
                        // `?pane=groups` opens the group tools and group
                        // visualisation docs scene.
                        app = crate::app::App::docs("groups").unwrap_or(app);
                    } else if search.contains("pane=vex-gaps") {
                        // `?pane=vex-gaps` opens the struct method and VEX gap
                        // docs scene.
                        app = crate::app::App::docs("vex-gaps").unwrap_or(app);
                    } else if search.contains("pane=poly-edit") {
                        // `?pane=poly-edit` opens the PolyDraw / PolyExpand2D /
                        // PolyFrame / PolyFill / PolyPath / PolyKnit scene.
                        app = crate::app::App::docs("poly-edit").unwrap_or(app);
                    } else if search.contains("pane=uv-sets") {
                        // `?pane=uv-sets` opens the multiple UV sets, Texture
                        // Border and Material Assign scene on the UV View.
                        app = crate::app::App::docs("uv-sets").unwrap_or(app);
                        cc.egui_ctx.data_mut(|data| {
                            data.insert_temp(egui::Id::new("stream-uv-view-mode"), 1usize);
                        });
                    } else if search.contains("pane=udim") {
                        // `?pane=udim` opens the UDIM Tiles docs scene with the
                        // 1001/1002 tile grid on the island UV view.
                        app = crate::app::App::docs("udim").unwrap_or(app);
                        cc.egui_ctx.data_mut(|data| {
                            data.insert_temp(egui::Id::new("stream-uv-view-mode"), 1usize);
                            data.insert_temp(egui::Id::new("stream-uv-selected-tile"), 1002u32);
                        });
                    } else if search.contains("pane=uv-bake") {
                        // `?pane=uv-bake` opens the UV Bake docs scene: the
                        // baked texture on the model and the bake status line.
                        app = crate::app::App::docs("uv-bake").unwrap_or(app);
                    } else if search.contains("pane=vop-vex") {
                        // `?pane=vop-vex` opens the docs VOP network scene with
                        // its compiled VEX panel shown, the same view as the
                        // `vop-vex` docs shot, so the browser can show and copy
                        // the VEX source of the same network.
                        app = crate::app::App::docs("vop-vex").unwrap_or(app);
                    } else if search.contains("pane=vop") {
                        // `?pane=vop` opens the same scene with the panel
                        // closed, the same view as the `vop` docs shot.
                        app = crate::app::App::docs("vop").unwrap_or(app);
                    } else if search.contains("pane=chop-animation") {
                        // `?pane=chop-animation` opens the animation depth
                        // scene: exported CHOP channels driving SOP and OBJ
                        // parameters with the Animation Editor open.
                        app = crate::app::App::docs("chop-animation").unwrap_or(app);
                    } else if search.contains("pane=point-cloud") {
                        // `?pane=point-cloud` opens the point cloud docs scene:
                        // a scattered sphere cloud coloured by attribute
                        // transfer from a bright core.
                        app = crate::app::App::docs("point-cloud").unwrap_or(app);
                    }
                    Ok(Box::new(app))
                }),
            )
            .await;
        match result {
            Ok(()) => REPAINT.with(|slot| {
                if let Some(ctx) = slot.borrow().clone() {
                    keep_canvas_sharp(watched_canvas, ctx);
                }
            }),
            Err(error) => web_sys::console::error_1(&error),
        }
    });
    Ok(())
}

/// What the app should do with a file the browser picker returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickedFile {
    Scene,
    Asset,
    EnvMap,
    /// A model file (`.bgeo`, `.bgeo.sc`, OBJ, glTF and the rest) read as
    /// bytes and kept as an inline data reference for the File SOP.
    Model,
    /// A Houdini add-on file (`.hda` or `.otl`), read as bytes and installed
    /// into the browser session's in-memory add-on store.
    Addon,
}

/// Open the browser file picker for a scene JSON file.
pub fn pick_text_file(accept: &str) {
    pick_file_for(PickedFile::Scene, accept);
}

/// Open the browser file picker for an asset file.
pub fn pick_asset_file(accept: &str) {
    pick_file_for(PickedFile::Asset, accept);
}

/// Open the browser file picker for an HDR or EXR environment map. The file
/// comes back as an inline base64 data reference.
pub fn pick_env_map_file() {
    pick_file_for(PickedFile::EnvMap, ".hdr,.exr");
}

/// Open the browser file picker for a Houdini add-on file (`.hda` or `.otl`).
/// Bytes come back as an inline base64 data reference.
pub fn pick_addon_file() {
    pick_file_for(PickedFile::Addon, ".hda,.otl");
}

/// Open the browser file picker for a model file. Bytes come back as an
/// inline base64 data reference carrying the file name so the importer picks
/// the right format (including `.bgeo` and gzip `.bgeo.sc`).
pub fn pick_model_file() {
    pick_file_for(
        PickedFile::Model,
        ".bgeo,.bgeo.sc,.obj,.stl,.glb,.gltf,.fbx,.usda,.usd",
    );
}

fn pick_file_for(kind: PickedFile, accept: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(document) = window.document() else {
        return;
    };
    let Ok(element) = document.create_element("input") else {
        return;
    };
    let Ok(input) = element.dyn_into::<web_sys::HtmlInputElement>() else {
        return;
    };
    input.set_type("file");
    input.set_accept(accept);
    input.set_id("stream-file-input");
    input.style().set_property("display", "none").ok();
    if let Some(body) = document.body() {
        let _ = body.append_child(&input);
    }

    let picker = input.clone();
    let on_change = Closure::<dyn FnMut()>::new(move || {
        let input = picker.clone();
        let Some(files) = input.files() else {
            return;
        };
        let Some(file) = files.get(0) else {
            return;
        };
        let name = file.name();
        if kind == PickedFile::EnvMap {
            let promise = file.array_buffer();
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(value) = wasm_bindgen_futures::JsFuture::from(promise).await {
                    let bytes = js_sys::Uint8Array::new(&value).to_vec();
                    let reference = format!(
                        "data:application/octet-stream;base64,{}",
                        crate::texture::encode_base64(&bytes)
                    );
                    PICKED.with(|slot| {
                        slot.borrow_mut().push((kind, name, reference));
                    });
                    REPAINT.with(|slot| {
                        if let Some(ctx) = slot.borrow().as_ref() {
                            ctx.request_repaint();
                        }
                    });
                }
            });
        } else if kind == PickedFile::Model || kind == PickedFile::Addon {
            let promise = file.array_buffer();
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(value) = wasm_bindgen_futures::JsFuture::from(promise).await {
                    let bytes = js_sys::Uint8Array::new(&value).to_vec();
                    let encoded_name = js_sys::encode_uri_component(&name)
                        .as_string()
                        .unwrap_or_else(|| name.clone());
                    let reference = format!(
                        "data:application/octet-stream;name={encoded_name};base64,{}",
                        crate::texture::encode_base64(&bytes)
                    );
                    PICKED.with(|slot| {
                        slot.borrow_mut().push((kind, name, reference));
                    });
                    REPAINT.with(|slot| {
                        if let Some(ctx) = slot.borrow_mut().as_ref() {
                            ctx.request_repaint();
                        }
                    });
                }
            });
        } else {
            let promise = file.text();
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(value) = wasm_bindgen_futures::JsFuture::from(promise).await
                    && let Some(text) = value.as_string()
                {
                    PICKED.with(|slot| slot.borrow_mut().push((kind, name, text)));
                    REPAINT.with(|slot| {
                        if let Some(ctx) = slot.borrow().as_ref() {
                            ctx.request_repaint();
                        }
                    });
                }
            });
        }
    });
    input.set_onchange(Some(on_change.as_ref().unchecked_ref()));
    on_change.forget();
    input.click();
}

/// Take every file the browser picker has returned since the last call.
pub fn take_picked() -> Vec<(PickedFile, String, String)> {
    PICKED.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}

/// Save bytes through the browser download flow.
pub fn download(name: &str, mime: &str, bytes: &[u8]) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(document) = window.document() else {
        return;
    };
    let array = js_sys::Uint8Array::from(bytes);
    let parts = js_sys::Array::new();
    parts.push(&array.buffer());
    let options = web_sys::BlobPropertyBag::new();
    let mut options = options;
    options.type_(mime);
    let Ok(blob) = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options) else {
        return;
    };
    let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else {
        return;
    };
    let Ok(element) = document.create_element("a") else {
        return;
    };
    if let Ok(anchor) = element.dyn_into::<web_sys::HtmlAnchorElement>() {
        anchor.set_href(&url);
        anchor.set_download(name);
        anchor.click();
    }
    let _ = web_sys::Url::revoke_object_url(&url);
}
