//! Helpers for getting a phone or simulator to use the proxy.

use std::path::Path;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// A QR code image of `text`, sized for on-screen scanning.
pub fn qr_image(text: &str) -> Option<Image> {
    const MODULE_PX: usize = 6;
    const QUIET_MODULES: usize = 4;
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    let width = code.width();
    let colors = code.to_colors();
    let side = (width + 2 * QUIET_MODULES) * MODULE_PX;
    let side_u32 = u32::try_from(side).ok()?;

    let white = Rgba8Pixel {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };
    let black = Rgba8Pixel {
        r: 0,
        g: 0,
        b: 0,
        a: 255,
    };
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(side_u32, side_u32);
    let pixels = buffer.make_mut_slice();
    pixels.fill(white);
    for (i, color) in colors.iter().enumerate() {
        if *color != qrcode::Color::Dark {
            continue;
        }
        let (mx, my) = (i % width + QUIET_MODULES, i / width + QUIET_MODULES);
        for y in my * MODULE_PX..(my + 1) * MODULE_PX {
            let row = y * side;
            pixels[row + mx * MODULE_PX..row + (mx + 1) * MODULE_PX].fill(black);
        }
    }
    Some(Image::from_rgba8(buffer))
}

/// Adds the root CA to the keychain of every booted iOS Simulator.
/// Returns a line for the user either way. Blocks while `xcrun` runs.
#[cfg(target_os = "macos")]
pub fn install_ca_in_simulators(cert: &Path) -> Result<String, String> {
    use std::process::Command;

    let out = Command::new("xcrun")
        .args(["simctl", "list", "devices", "booted", "-j"])
        .output()
        .map_err(|e| format!("Could not run xcrun ({e}). Install Xcode first."))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    let booted = booted_simulators(&out.stdout)?;
    if booted.is_empty() {
        return Err("No iOS Simulator is running. Start one from Xcode, then try again.".into());
    }

    let mut done = Vec::new();
    let mut failed = Vec::new();
    for (name, udid) in booted {
        let res = Command::new("xcrun")
            .args(["simctl", "keychain", &udid, "add-root-cert"])
            .arg(cert)
            .output();
        match res {
            Ok(o) if o.status.success() => done.push(name),
            Ok(o) => failed.push(format!(
                "{name}: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            )),
            Err(e) => failed.push(format!("{name}: {e}")),
        }
    }
    if failed.is_empty() {
        Ok(format!(
            "Installed in {}. Restart the app in the simulator to pick it up.",
            done.join(", ")
        ))
    } else {
        Err(format!("Failed for {}", failed.join("; ")))
    }
}

#[cfg(not(target_os = "macos"))]
pub fn install_ca_in_simulators(_cert: &Path) -> Result<String, String> {
    Err("iOS Simulators only run on macOS.".into())
}

/// (name, udid) of each booted device in `xcrun simctl list devices booted -j` output.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn booted_simulators(json: &[u8]) -> Result<Vec<(String, String)>, String> {
    let v: serde_json::Value =
        serde_json::from_slice(json).map_err(|e| format!("Unexpected simctl output: {e}"))?;
    let mut found = Vec::new();
    if let Some(runtimes) = v["devices"].as_object() {
        for devices in runtimes.values() {
            for d in devices.as_array().into_iter().flatten() {
                if d["state"] == "Booted"
                    && let (Some(name), Some(udid)) = (d["name"].as_str(), d["udid"].as_str())
                {
                    found.push((name.to_owned(), udid.to_owned()));
                }
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_image_has_quiet_zone_and_dark_modules() {
        let img = qr_image("http://192.168.1.20:8899/").unwrap();
        let size = img.size();
        assert_eq!(size.width, size.height);
        assert!(size.width >= 150);
        let buf = img.to_rgba8().unwrap();
        let px = buf.as_slice();
        assert_eq!(px[0].r, 255, "top-left corner is quiet zone");
        assert!(px.iter().any(|p| p.r == 0), "has dark modules");
    }

    #[test]
    fn parses_booted_simulators() {
        let json = br#"{"devices":{
            "com.apple.CoreSimulator.SimRuntime.iOS-18-0":[
                {"name":"iPhone 16","udid":"AAA","state":"Booted"},
                {"name":"iPad","udid":"BBB","state":"Shutdown"}],
            "com.apple.CoreSimulator.SimRuntime.iOS-17-5":[
                {"name":"iPhone 15","udid":"CCC","state":"Booted"}]}}"#;
        let mut found = booted_simulators(json).unwrap();
        found.sort();
        assert_eq!(
            found,
            vec![
                ("iPhone 15".into(), "CCC".into()),
                ("iPhone 16".into(), "AAA".into())
            ]
        );
        assert!(booted_simulators(b"{}").unwrap().is_empty());
        assert!(booted_simulators(b"not json").is_err());
    }
}
