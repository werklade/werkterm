//! Detects whether Werkterm runs inside a virtual machine (Linux only, #90).
//!
//! Virtual graphics adapters usually leave the drawing to the processor, so animations
//! that run on their own are held back there.

use std::fs;
use std::path::Path;

/// Vendor or product names (lower case) that hypervisors write into the DMI tables.
/// Microsoft is listed by product only: the vendor name is also on Surface devices.
const DMI_MARKERS: [&str; 10] = [
    "vmware",
    "virtualbox",
    "innotek",
    "qemu",
    "kvm",
    "bochs",
    "xen",
    "parallels",
    "virtual machine",
    "apple virtualization",
];

/// `root` is `/` at runtime and a fake tree in tests. Any read error counts as "not detected".
fn detect(root: &Path) -> bool {
    // Fixed kernel interfaces (sysfs/procfs), identical on every distribution.
    let dmi = root.join("sys").join("class").join("dmi").join("id");
    let named = ["sys_vendor", "product_name"].iter().any(|file| {
        fs::read_to_string(dmi.join(file)).is_ok_and(|text| {
            let text = text.to_lowercase();
            DMI_MARKERS.iter().any(|marker| text.contains(marker))
        })
    });
    // x86 guests: the hypervisor announces itself as a CPU flag, whatever its name.
    named
        || fs::read_to_string(root.join("proc").join("cpuinfo")).is_ok_and(|text| {
            text.lines()
                .filter(|line| line.starts_with("flags"))
                .any(|line| line.split_whitespace().any(|flag| flag == "hypervisor"))
        })
}

/// True on Linux inside a virtual machine; always false on other systems.
#[tauri::command]
pub async fn virtual_machine() -> bool {
    cfg!(target_os = "linux") && detect(Path::new("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detected(name: &str, vendor: &str, product: &str, cpuinfo: &str) -> bool {
        let root =
            std::env::temp_dir().join(format!("werkterm-vm-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let dmi = root.join("sys").join("class").join("dmi").join("id");
        fs::create_dir_all(&dmi).unwrap();
        fs::create_dir_all(root.join("proc")).unwrap();
        fs::write(dmi.join("sys_vendor"), format!("{vendor}\n")).unwrap();
        fs::write(dmi.join("product_name"), format!("{product}\n")).unwrap();
        fs::write(root.join("proc").join("cpuinfo"), cpuinfo).unwrap();
        let result = detect(&root);
        let _ = fs::remove_dir_all(&root);
        result
    }

    #[test]
    fn known_hypervisors_are_detected_by_name() {
        for (name, vendor, product) in [
            ("vmware", "VMware, Inc.", "VMware Virtual Platform"),
            ("virtualbox", "innotek GmbH", "VirtualBox"),
            ("qemu", "QEMU", "Standard PC (Q35 + ICH9, 2009)"),
            ("hyperv", "Microsoft Corporation", "Virtual Machine"),
            ("xen", "Xen", "HVM domU"),
        ] {
            assert!(detected(name, vendor, product, ""), "{name}");
        }
    }

    #[test]
    fn real_computers_are_not_detected() {
        let cpu = "processor\t: 0\nmodel name\t: hypervisor test CPU\nflags\t\t: fpu vmx sse2\n";
        assert!(!detected("lenovo", "LENOVO", "20XW00", cpu));
        assert!(!detected(
            "surface",
            "Microsoft Corporation",
            "Surface Laptop 5",
            cpu
        ));
    }

    #[test]
    fn the_cpu_flag_detects_unnamed_hypervisors() {
        let cpu = "processor\t: 0\nflags\t\t: fpu sse2 hypervisor lahf_lm\n";
        assert!(detected("flag", "ACME", "Cloud Server", cpu));
    }

    #[test]
    fn missing_files_are_not_detected() {
        assert!(!detect(
            &std::env::temp_dir().join("werkterm-vm-test-does-not-exist")
        ));
    }
}
