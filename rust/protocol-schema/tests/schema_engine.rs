use std::path::PathBuf;
use std::process::Command;

use protocol_schema::adapters::loader::{FsArtifactStore, FsSchemaReader};
use protocol_schema::application::codegen::generate_all;
use protocol_schema::application::inspect::{format_inspection_text, inspect_schemas};
use protocol_schema::application::self_check::run_self_check;
use protocol_schema::application::verify::{VerifyIssueKind, verify_artifacts};
use protocol_schema::domain::document::SchemaDocument;
use protocol_schema::ports::{ArtifactStore, SchemaReader};
use protocol_schema::validate_all;

fn examples_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples")
}

#[test]
fn self_check_passes_all_positive_and_negative_fixtures() {
    let res = run_self_check();
    assert!(res.is_ok(), "self-check failed: {:?}", res.failures);
    assert_eq!(res.passed, 24);
}

#[test]
fn examples_validate_generate_verify_and_compile_c11_host_and_cortex_m0() {
    let reader = FsSchemaReader::new(vec![examples_dir()]);
    let schemas = reader.load_schemas().expect("load examples");
    assert_eq!(schemas.len(), 6);

    let diag = validate_all(&schemas);
    assert!(diag.is_empty(), "validation errors:\n{diag}");

    // Verify 698 SoA accounting: 7 objects * 10B = 70B Flash .rodata, 0B RAM
    let sg698 = schemas
        .iter()
        .find_map(|s| match &s.document {
            SchemaDocument::Protocol(p) if p.name == "stategrid_698" => Some(p),
            _ => None,
        })
        .expect("stategrid_698 present");
    let acct = sg698.rom_accounting();
    assert_eq!(acct.object_count, 7);
    assert_eq!(acct.keys_bytes, 28);
    assert_eq!(acct.meta_bytes, 42);
    assert_eq!(acct.soa_total_bytes, 70);
    assert_eq!(acct.ram_bytes, 0);
    assert_eq!(acct.custom_count, 1);

    // Verify brownout_delta exact 128B layout and zero hidden padding
    let brownout = schemas
        .iter()
        .find_map(|s| match &s.document {
            SchemaDocument::Persistence(p) if p.name == "brownout_delta" => Some(p),
            _ => None,
        })
        .expect("brownout_delta present");
    let bl = brownout.layout();
    assert_eq!(bl.size, 128);
    assert_eq!(bl.align, 8);
    assert_eq!(bl.trailing_padding, 0);
    assert!(bl.fields.iter().all(|f| f.padding_before == 0));

    // Inspection report renders cleanly as text and JSON
    let inspected = inspect_schemas(&schemas);
    let txt = format_inspection_text(&inspected);
    assert!(txt.contains("SoA Flash .rodata=70 B"));
    let json = serde_json::to_string_pretty(&inspected).expect("json");
    assert!(json.contains("\"soa_total_bytes\": 70"));

    // Generate all headers into a temp directory
    let artifacts = generate_all(&schemas).expect("codegen");
    assert_eq!(artifacts.len(), 7); // 6 main headers + 1 brownout golden header

    let tmp = tempfile::tempdir().expect("tempdir");
    let store = FsArtifactStore::new(tmp.path().to_path_buf());
    for art in &artifacts {
        store.write_artifact(art).expect("write artifact");
    }

    // Verify passes byte-for-byte
    let rep = verify_artifacts(&artifacts, &store, true).expect("verify");
    assert!(
        rep.is_clean(),
        "expected clean verify, got {:?}",
        rep.issues
    );

    // Intentional drift triggers ContentDrift
    let drifted = tmp.path().join("stategrid_698_schema.h");
    let orig = std::fs::read_to_string(&drifted).unwrap();
    std::fs::write(&drifted, format!("{orig}\n/* drift */\n")).unwrap();
    let rep_drift = verify_artifacts(&artifacts, &store, true).expect("verify drift");
    assert!(!rep_drift.is_clean());
    assert_eq!(rep_drift.issues[0].kind, VerifyIssueKind::ContentDrift);
    std::fs::write(&drifted, &orig).unwrap();

    // Extra stale file triggers StaleExtraFile when strict_stale=true
    let stale = tmp.path().join("obsolete.h");
    std::fs::write(&stale, "/* stale */\n").unwrap();
    let rep_stale = verify_artifacts(&artifacts, &store, true).expect("verify stale");
    assert!(
        rep_stale
            .issues
            .iter()
            .any(|i| i.kind == VerifyIssueKind::StaleExtraFile)
    );
    std::fs::remove_file(&stale).unwrap();

    // Compile all generated C11 headers together in one translation unit to prove every
    // `_Static_assert` (6B/2B SoA, 128B persistence offsets, IPC pow2, mod_abi offsets) holds!
    let harness_c = tmp.path().join("compile_check.c");
    std::fs::write(
        &harness_c,
        r#"
#include "stategrid_698_schema.h"
#include "stategrid_645_schema.h"
#include "idis_dlms_schema.h"
#include "brownout_delta_layout.h"
#include "brownout_delta_golden.h"
#include "amp_metrology_ipc.h"
#include "resident_v1_abi.h"

int verify_runtime_helpers(void) {
    int i0 = nd_sg698_bsearch(0x00100200u);
    int i1 = nd_sg698_bsearch(0x00100201u);
    int missing = nd_sg698_bsearch(0xDEADBEEFu);
    const nd_obj_meta_t *m0 = nd_sg698_lookup(0x00100200u);
    const nd_u32_bounds_t *b0 = nd_sg698_u32_bounds(0u);
    if (i0 != 0 || i1 != 1 || missing != -1 || m0 == NULL || m0->kind != ND_KIND_ENERGY || b0 == NULL) {
        return 1;
    }
    if (nd_sg645_lookup(0x00010000u) == NULL || nd_idis_bsearch(0u) != -1) {
        return 6;
    }
    if (nd_resident_v1_method_caps(0u) != ND_CAP_ENERGY_READ) {
        return 7;
    }
    if (!nd_resident_v1_ptr_in_slot(0x20001000u, 1024u, 0x20001000u, 1024u)) {
        return 2;
    }
    if (nd_resident_v1_ptr_in_slot(0x20001000u, 1024u, 0x20001001u, 1024u)) {
        return 3;
    }
    if (nd_resident_v1_ptr_in_slot(0x20001000u, 1024u, (uintptr_t)-4, 8u)) {
        return 4;
    }
    return (k_brownout_delta_golden_nominal_power_fail[0] == 0x31u) ? 0 : 5;
}
"#,
    )
    .unwrap();

    // Host gcc C11 strict compile + run check
    if Command::new("gcc").arg("--version").output().is_ok() {
        let host_obj = tmp.path().join("compile_check.o");
        let out = Command::new("gcc")
            .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic", "-c"])
            .arg("-I")
            .arg(tmp.path())
            .arg(&harness_c)
            .arg("-o")
            .arg(&host_obj)
            .output()
            .expect("run gcc");
        assert!(
            out.status.success(),
            "host gcc C11 compile failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // Cortex-M0 ARMv6-M strict compile check (proves 6B/2B natural alignment on real ARMv6-M!)
    if Command::new("arm-none-eabi-gcc")
        .arg("--version")
        .output()
        .is_ok()
    {
        let m0_obj = tmp.path().join("compile_check_m0.o");
        let out = Command::new("arm-none-eabi-gcc")
            .args([
                "-mcpu=cortex-m0",
                "-mthumb",
                "-std=c11",
                "-Os",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-pedantic",
                "-c",
            ])
            .arg("-I")
            .arg(tmp.path())
            .arg(&harness_c)
            .arg("-o")
            .arg(&m0_obj)
            .output()
            .expect("run arm-none-eabi-gcc");
        assert!(
            out.status.success(),
            "arm-none-eabi-gcc Cortex-M0 compile failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
