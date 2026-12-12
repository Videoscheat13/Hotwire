//! VODKA's runtimes: the Direct3D 12 Agility SDK, SDL3, DLSS, FidelityFX, XeSS, Streamline and
//! the MFG Unlocker. They aren't in VODKA's zip; like VODKA's own launcher, Hotwire downloads them
//! from their official sources and checks every file against the SHA-256 VODKA pins.
//! The table is VODKA's (launcher/src-tauri/src/runtimes.rs).

use crate::core::{download, download_dir, sha256_file, Res};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub struct Member {
    /// Where it goes, relative to the package's folder.
    pub name: &'static str,
    /// Its path inside the archive (Files packages download `name` itself).
    in_archive: &'static str,
    sha256: &'static str,
}

const fn m(name: &'static str, in_archive: &'static str, sha256: &'static str) -> Member {
    Member { name, in_archive, sha256 }
}

pub enum Source {
    /// One archive; `pin` is its own SHA-256 when VODKA pins it.
    Archive { url: &'static str, pin: Option<&'static str> },
    /// Each member downloaded as `<base>/<name>`.
    Files { base: &'static str },
}

pub struct Package {
    pub id: &'static str,
    pub title: &'static str,
    pub detail: &'static str,
    /// Folder beside vodka.exe ("" = beside it).
    pub folder: &'static str,
    pub source: Source,
    pub members: &'static [Member],
}

const DLSS: &str = "https://github.com/NVIDIA/DLSS/raw/9981c6350dc58c0ce21f024fd65e31e851c31689/lib/Windows_x86_64/rel";

pub const PACKAGES: &[Package] = &[
    Package {
        id: "agility",
        title: "Direct3D 12 Agility SDK 1.620.2",
        detail: "Microsoft's Direct3D 12 runtime. VODKA needs it to start.",
        folder: "D3D12",
        source: Source::Archive {
            url: "https://api.nuget.org/v3-flatcontainer/microsoft.direct3d.d3d12/1.620.2/microsoft.direct3d.d3d12.1.620.2.nupkg",
            pin: None,
        },
        members: &[
            m("D3D12Core.dll", "build/native/bin/x64/D3D12Core.dll", "70A6D47D335B4A15180544C01A35B84474522A369DC582D85FE057313A3AEAA0"),
            m("LICENSE.txt", "LICENSE.txt", "c30b054818f141f016901bbb6260069bed3bdb0ee30bbad52f389258ec1a50af"),
        ],
    },
    Package {
        id: "sdl",
        title: "SDL3 3.4.20",
        detail: "Window and controller support.",
        folder: "",
        source: Source::Archive { url: "https://github.com/libsdl-org/SDL/releases/download/release-3.4.20/SDL3-3.4.20-win32-x64.zip", pin: None },
        members: &[
            m("SDL3.dll", "SDL3.dll", "66844F10251CC1C10619ED5D8E4E3224F564900EE6D69BA87D63DE782ADDAE40"),
            m("sdl3-license.txt", "LICENSE.txt", "1c040b8271b37e5076359f8fd54240e371114112924d2df81ef87c7d6a1dfdfd"),
        ],
    },
    Package {
        id: "dlss",
        title: "NVIDIA DLSS 310.9.16",
        detail: "DLSS upscaling for GeForce RTX.",
        folder: "dlss",
        source: Source::Files { base: DLSS },
        members: &[m("nvngx_dlss.dll", "", "d00b5b0ab29c3ca101b70c3a5ecb3a01b7ef33766a3383a28a18623083e6123e")],
    },
    Package {
        id: "dlss-rr",
        title: "NVIDIA DLSS Ray Reconstruction 310.9.16",
        detail: "Less noise in reflections and lighting on RTX cards.",
        folder: "dlss",
        source: Source::Files { base: DLSS },
        members: &[m("nvngx_dlssd.dll", "", "b49435ae346f227feafe7bbe937d88277ea0ee7323975ec06488f377fdb46cee")],
    },
    Package {
        id: "dlss-int8",
        title: "DLSS INT8 Accelerator 0.4.3-bugfix2",
        detail: "Speeds up DLSS on RTX 20 and 30 series cards.",
        folder: "dlss-int8",
        source: Source::Archive {
            url: "https://github.com/sdli1995/dlssg_for_sm86/releases/download/0.4.3-bugfix2/dlssg-release-0.4.3-bugfix2-x64.zip",
            pin: Some("032735c063d372d52961ca4583d449fa2f800be74d5d6373da3ee9b574bc0860"),
        },
        members: &[
            // A private name, so Windows only loads it when VODKA asks for it.
            m("dlssg_sm86.dll", "version.dll", "898190fe1521027cd6b3a2a881a2558a993be7dbf9c94ec90c6128e36f634a56"),
            m("dlssg_sm86/backend/sm86_backend.dll", "dlssg_sm86/backend/sm86_backend.dll", "2e73ff16db16cf75bd9aecfdbe918520c112db4595572602bab0be311e472fdb"),
            m("dlssg_sm86/kernels/fg_kernels.dll", "dlssg_sm86/kernels/fg_kernels.dll", "1b98a185873edefbfac0fbc2874b1da85289b84c963d340f87c7cc5e7eaff7b3"),
            m("dlssg_sm86/runtime/nvngx_dlssg.dll", "dlssg_sm86/runtime/nvngx_dlssg.dll", "cadee1aa6db3907babdc3285da2aebc4553d92b89c38ba3eae8abd8bba1bea72"),
            m("dlssg_sm86/sr/nvngx_dlss.dll", "dlssg_sm86/sr/nvngx_dlss.dll", "858ccff96360c3098db9264cd6f13d04a027e09b6ce7ad5bbc297570e824b4f2"),
            m("dlssg_sm86/sr/sr_kernels.dll", "dlssg_sm86/sr/sr_kernels.dll", "da77fb2ee39137145545511b68a179c85942b32615ddc615dcc4807a9c48801c"),
            m("dlssg_sm86/rr/nvngx_dlssd.dll", "dlssg_sm86/rr/nvngx_dlssd.dll", "8be37e0da7a04852a84e45315f7d231ca59a3c3c71f6b4ea9680e883966b3cbf"),
            m("dlssg_sm86/rr/rr_kernels.dll", "dlssg_sm86/rr/rr_kernels.dll", "66450c1e516c8341323adb95eb4b872b8165ee6bec0edc0c7919368c94d4cc7a"),
            m("THIRD_PARTY_NOTICES.txt", "THIRD_PARTY_NOTICES.txt", "4963071aad4988b4b2323a35eb36ae0fbb23faba3d50be03cf0d85313f5206b9"),
        ],
    },
    Package {
        id: "fsr",
        title: "AMD FidelityFX 2.4.0",
        detail: "FSR upscaling and 2× frame generation.",
        folder: "fsr",
        source: Source::Files {
            base: "https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/raw/7539ae8b6568ad29ed78a753404351daf3b5cca7/Kits/FidelityFX/signedbin",
        },
        members: &[
            m("amd_fidelityfx_loader_dx12.dll", "", "e2191d3c0828be45eb8affd4e3ec0378f2293adc345b772a7170edcf3b021ecb"),
            m("amd_fidelityfx_upscaler_dx12.dll", "", "aad4fccccb29084a655f9a4f9f613bd22c8c03fb4a0f8840148cc6543b4ccace"),
            m("amd_fidelityfx_framegeneration_dx12.dll", "", "e6843252f58b0341a0d80f6a20bc0d840643ee95bc48c22cac08745344577bb6"),
        ],
    },
    Package {
        id: "xess",
        title: "Intel XeSS 3.0.2",
        detail: "XeSS upscaling and frame generation.",
        folder: "xess",
        source: Source::Archive {
            url: "https://github.com/intel/xess/releases/download/v3.0.2/XeSS_SDK_3.0.2.zip",
            pin: Some("88b8a373f30e33f3558a77a93e634f11b8132fc3047ea1a8edeead32b8471990"),
        },
        members: &[
            m("libxess.dll", "bin/libxess.dll", "251659dd84a3e84de67c886a4186e01f3eca49b00641906fe38bb6b807e5d5b7"),
            m("libxess_fg.dll", "bin/libxess_fg.dll", "ec5e0c65e075570c6ede72618bb666d0be0c2e10b2ea9762c0fe8cb8e375ab27"),
            m("libxell.dll", "bin/libxell.dll", "d2030dcd694fda8f2ec7e044b13e6db8f0b56d4ba9113a5efad334e3f3ded8c7"),
            m("LICENSE.txt", "LICENSE.txt", "784be42c39a4a4d03cf85d88e15e59d75828fca773ce45b8dbfffbd7eaf208df"),
        ],
    },
    Package {
        id: "streamline",
        title: "NVIDIA Streamline 2.14.16",
        detail: "DLSS frame generation and NVIDIA Reflex.",
        folder: "streamline",
        source: Source::Archive {
            url: "https://github.com/NVIDIA-RTX/Streamline/releases/download/v2.14.16/streamline-sdk-v2.14.16.zip",
            pin: Some("32041e51db0cab709a271b72a352281b690c2abbd669a827809401a5dd23956b"),
        },
        members: &[
            m("sl.interposer.dll", "bin/x64/sl.interposer.dll", "b1d7395aebd7b9722841d64dcf7433680020b6a8e421f851c16d5ba0c2182edf"),
            m("sl.common.dll", "bin/x64/sl.common.dll", "38eea3b4209afc455636ea372b5933d65fcc13becec6c84d101dcfc4d8648f75"),
            m("sl.dlss_g.dll", "bin/x64/sl.dlss_g.dll", "3ed9538df724993bea8a050195a6a78b9c8c8a566d5b05ade477aab3c390e90f"),
            m("sl.reflex.dll", "bin/x64/sl.reflex.dll", "443577e869352436ff7ec8f4d9c90418d3e95368436ce219261e0f4f07a38122"),
            m("sl.pcl.dll", "bin/x64/sl.pcl.dll", "5698c38e722318681f215c9fe68e45b9bedd51378acc699d8eee26e961e57770"),
            m("nvngx_dlssg.dll", "bin/x64/nvngx_dlssg.dll", "8d59d49b36410dd6b62fef2503a5871d347415bd85d943fa0848563a95dd50c7"),
        ],
    },
    Package {
        id: "mfg",
        title: "Universal MFG-Unlocker 1.7.3",
        detail: "DLSS frame generation on RTX 20, 30 and 40 series cards.",
        folder: "mfg",
        source: Source::Archive {
            url: "https://github.com/dashdogy/MFG-Unlocker/releases/download/v1.7.3/MFGUnlocker-v1.7.3.zip",
            pin: Some("004a22747fd00aa0ea906b5d9a6f2f7ef35578631b7f3849da73cba811cd1222"),
        },
        members: &[m("MFGUnlocker.dll", "MFGUnlocker.dll", "ae31d1d40ad47c017e7a61c94b40ee828475ebc544bf4a84711c70b7fa46db7c")],
    },
];

fn file_of(root: &Path, p: &Package, mem: &Member) -> PathBuf {
    root.join(p.folder).join(mem.name)
}

/// Every file of the package is there (quick: doesn't read them).
pub fn present(root: &Path, p: &Package) -> bool {
    p.members.iter().all(|mem| file_of(root, p, mem).is_file())
}

pub fn present_count(root: &Path) -> usize {
    PACKAGES.iter().filter(|p| present(root, p)).count()
}

pub fn missing(root: &Path) -> Vec<&'static Package> {
    PACKAGES.iter().filter(|p| !present(root, p)).collect()
}

/// The files of the package that are missing or don't match their SHA-256.
pub fn broken(root: &Path, p: &Package) -> Vec<&'static str> {
    p.members
        .iter()
        .filter(|mem| sha256_file(&file_of(root, p, mem)).map(|h| !h.eq_ignore_ascii_case(mem.sha256)).unwrap_or(true))
        .map(|mem| mem.name)
        .collect()
}

fn sha256_reader(mut r: impl Read) -> Res<String> {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = r.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Writes `data` to `to` only if it matches `sha256`: a file that fails never replaces one that is there.
fn place(mut data: impl Read, to: &Path, sha256: &str, name: &str) -> Res<()> {
    let parent = to.parent().ok_or("bad runtime path")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let part = to.with_extension("hotwire-part");
    {
        let mut out = fs::File::create(&part).map_err(|e| e.to_string())?;
        std::io::copy(&mut data, &mut out).map_err(|e| e.to_string())?;
    }
    let got = sha256_file(&part)?;
    if !got.eq_ignore_ascii_case(sha256) {
        let _ = fs::remove_file(&part);
        return Err(format!("{name} doesn't match its SHA-256. Nothing was changed."));
    }
    fs::rename(&part, to).map_err(|e| format!("{name}: {e}"))
}

/// Downloads and installs one package. `progress(text, done, total)` is called while it downloads.
pub fn install(root: &Path, p: &Package, progress: &mut dyn FnMut(&str, u64, u64)) -> Res<()> {
    let work = download_dir().join("runtimes");
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let result = (|| -> Res<()> {
        match p.source {
            Source::Files { base } => {
                for mem in p.members {
                    let to = file_of(root, p, mem);
                    if sha256_file(&to).is_ok_and(|h| h.eq_ignore_ascii_case(mem.sha256)) {
                        continue;
                    }
                    let tmp = work.join(mem.name.replace('/', "_"));
                    download(&format!("{base}/{}", mem.name), &tmp, 0, |d, t| progress(mem.name, d, t))?;
                    place(fs::File::open(&tmp).map_err(|e| e.to_string())?, &to, mem.sha256, mem.name)?;
                }
            }
            Source::Archive { url, pin } => {
                let tmp = work.join(format!("{}.zip", p.id));
                download(url, &tmp, 0, |d, t| progress(p.title, d, t))?;
                let mut f = fs::File::open(&tmp).map_err(|e| e.to_string())?;
                if let Some(pin) = pin {
                    if !sha256_reader(&mut f)?.eq_ignore_ascii_case(pin) {
                        return Err(format!("the {} download doesn't match its SHA-256. Nothing was changed.", p.title));
                    }
                    f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
                }
                let mut z = zip::ZipArchive::new(f).map_err(|e| format!("{}: {e}", p.title))?;
                for mem in p.members {
                    let entry = z.by_name(mem.in_archive).map_err(|e| format!("{} isn't in the {} download ({e})", mem.in_archive, p.title))?;
                    place(entry, &file_of(root, p, mem), mem.sha256, mem.name)?;
                }
            }
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&work);
    result.map_err(|e| format!("{}: {e}", p.title))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_file_never_replaces_a_good_one() {
        let d = std::env::temp_dir().join(format!("hotwire-rt-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let to = d.join("sample.dll");
        fs::write(&to, "original").unwrap();
        // sha256("abc")
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(place(&b"modified"[..], &to, abc, "sample.dll").is_err());
        assert_eq!(fs::read_to_string(&to).unwrap(), "original");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1, "no part file left");
        place(&b"abc"[..], &to, abc, "sample.dll").unwrap();
        assert_eq!(fs::read_to_string(&to).unwrap(), "abc");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn table_is_complete() {
        assert_eq!(PACKAGES.len(), 9);
        for p in PACKAGES {
            for mem in p.members {
                assert_eq!(mem.sha256.len(), 64, "{}", mem.name);
                if matches!(p.source, Source::Archive { .. }) {
                    assert!(!mem.in_archive.is_empty(), "{}", mem.name);
                }
            }
        }
    }
}
