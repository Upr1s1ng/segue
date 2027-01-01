use windows::core::{s, PCSTR};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};

fn shader(src: &str, entry: PCSTR, target: PCSTR, file: &str) {
    let (mut blob, mut err) = (None, None);
    let r = unsafe {
        D3DCompile(src.as_ptr() as _, src.len(), None, None, None, entry, target, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut blob, Some(&mut err))
    };
    let bytes = |b: &windows::Win32::Graphics::Direct3D::ID3DBlob| unsafe {
        std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec()
    };
    if r.is_err() {
        panic!("{file}: {}", err.map(|e| String::from_utf8_lossy(&bytes(&e)).into_owned()).unwrap_or_default());
    }
    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join(file);
    std::fs::write(out, bytes(&blob.unwrap())).unwrap();
}

fn main() {
    println!("cargo:rerun-if-changed=src/scene.hlsl");
    println!("cargo:rerun-if-changed=src/pictures.hlsl");
    println!("cargo:rerun-if-changed=src/travel.hlsl");
    println!("cargo:rerun-if-changed=src/alive.hlsl");
    println!("cargo:rerun-if-changed=src/lean.hlsl");
    println!("cargo:rerun-if-changed=src/blend.hlsl");
    println!("cargo:rerun-if-changed=assets/segue.ico");
    println!("cargo:rerun-if-changed=build.rs");
    let read = |f: &str| std::fs::read_to_string(f).unwrap();
    let scene = read("src/scene.hlsl");
    let pictures = scene.clone() + &read("src/pictures.hlsl");
    let blend = pictures.clone() + &read("src/blend.hlsl");
    let travel = scene.clone() + &read("src/travel.hlsl");
    let alive = scene.clone() + &read("src/alive.hlsl") + &read("src/lean.hlsl");
    let of = |name: &str| std::ffi::CString::new(name).unwrap();
    let mut jobs = vec![(&scene, of("vs"), "vs".to_string()), (&scene, of("vs_blobs"), "vs_blobs".into())];
    jobs.extend(["ribbons", "blobs", "ink", "overlay"].map(|n| (&scene, of(&format!("ps_{n}")), n.into())));
    jobs.extend(["melt", "bleed", "silk", "rings", "depth", "match"].map(|n| (&pictures, of(&format!("ps_{n}")), n.into())));
    jobs.extend(["flight", "shape", "glow", "grains", "strokes"].map(|n| (&blend, of(&format!("ps_{n}")), n.into())));
    jobs.push((&blend, of("vs_strokes"), "vs_strokes".into()));
    jobs.push((&travel, of("ps_travel"), "travel".into()));
    jobs.push((&alive, of("ps_alive"), "alive".into()));
    jobs.push((&alive, of("ps_lean"), "lean".into()));
    // Each of the other styles is a file of its own on top of the common part.
    println!("cargo:rerun-if-changed=src/styles");
    let own: Vec<(String, String)> = std::fs::read_dir("src/styles")
        .unwrap()
        .map(|f| f.unwrap().path())
        .map(|f| (f.file_stem().unwrap().to_str().unwrap().into(), scene.clone() + &read(f.to_str().unwrap())))
        .collect();
    jobs.extend(own.iter().map(|(n, src)| (src, of("ps_style"), n.clone())));
    // The places with a camera. Those made of triangles also say where the corners are.
    println!("cargo:rerun-if-changed=src/scenes");
    println!("cargo:rerun-if-changed=src/space.hlsl");
    let space = scene.clone() + &read("src/space.hlsl");
    let places: Vec<(String, String)> = std::fs::read_dir("src/scenes")
        .unwrap()
        .map(|f| f.unwrap().path())
        .map(|f| (f.file_stem().unwrap().to_str().unwrap().into(), space.clone() + &read(f.to_str().unwrap())))
        .collect();
    for (n, src) in &places {
        jobs.push((src, of("ps_style"), n.clone()));
        if src.contains("vs_solid(") {
            jobs.push((src, of("vs_solid"), format!("vs_{n}")));
            jobs.push((src, of("ps_solid"), format!("solid_{n}")));
        }
    }
    jobs.push((&space, of("ps_merge"), "merge".into()));
    std::thread::scope(|s| {
        for (src, entry, name) in &jobs {
            let target = if name.starts_with("vs") { s!("vs_5_0") } else { s!("ps_5_0") };
            let target = target.0 as usize; // a pointer to a constant may go to another thread
            s.spawn(move || shader(src, PCSTR(entry.as_ptr() as _), PCSTR(target as _), &format!("{name}.cso")));
        }
    });

    let mut r = winresource::WindowsResource::new();
    r.set("CompanyName", "Segue")
        .set("ProductName", "Segue")
        .set("FileDescription", "Segue")
        .set("LegalCopyright", "Copyright (C) 2026 Segue")
        .set("OriginalFilename", "segue.exe")
        .set_icon("assets/segue.ico")
        .set_manifest(
            r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
<requestedExecutionLevel level="asInvoker" uiAccess="false"/>
</requestedPrivileges></security></trustInfo>
<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
<supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
</application></compatibility>
<application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
<dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
</windowsSettings></application>
</assembly>"#,
        );
    r.compile().expect("resource compile");
}
