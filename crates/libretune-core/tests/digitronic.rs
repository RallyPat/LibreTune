use libretune_core::{
    datalog::stag_osc,
    digitronic::{Group, Settings},
};

fn fixed() -> Vec<u8> {
    let mut b = vec![0; 700];
    b[..12].copy_from_slice(b"\x09StagUstV2\0\x02");
    b[14] = 18;
    b[15] = 60;
    b[16] = 0xa5;
    b[26] = 0b0000_1000;
    b[27] = 35;
    b[28] = 125;
    b[29] = 0x9a;
    b[35] = 60;
    b[52..308].fill(115);
    b[311..313].copy_from_slice(&400u16.to_le_bytes());
    b[313..321].fill(128);
    b[322] = (-10i8) as u8;
    b[326..695].fill(128);
    b[695] = 25;
    b
}

fn modern() -> Vec<u8> {
    let mut b = vec![0; 64];
    b[..11].copy_from_slice(b"\x09NoweUstV2\0");
    let id = b"StagUst_TKontrolerStag_v2";
    b[11] = id.len() as u8;
    b[12..12 + id.len()].copy_from_slice(id);
    b[62] = 1;
    b[63] = 2;
    fn block(b: &mut Vec<u8>, n: usize, v: u8) {
        b.extend(1u32.to_le_bytes());
        b.extend((n as u32).to_le_bytes());
        b.push(0xc3);
        b.extend(std::iter::repeat_n(v, n));
    }
    for (i, v) in [11, 2, 16, 3, 0, 9, 10, 5, 1, 1, 2, 4, 11]
        .into_iter()
        .enumerate()
    {
        block(&mut b, if i == 4 { 2 } else { 1 }, v);
    }
    for i in 0..66 {
        if i == 8 {
            b.extend([2, 0, 0, 0, 1, 2, 0, 0, 0, 0]);
        }
        let width = match i {
            2 | 3 | 47 | 56 => 2,
            41 => 256,
            61 => 338,
            62 => 26,
            63 => 5,
            _ => 1,
        };
        let v = match i {
            20 => 42,
            21 => 115,
            25 => 50,
            41 => 125,
            48..=55 | 61..=63 => 128,
            _ => 0,
        };
        block(&mut b, width, v);
    }
    b.extend(b"uninterpreted extension");
    b
}

fn field(s: &Settings, name: &str, index: Option<usize>) -> usize {
    s.fields()
        .iter()
        .position(|f| f.name == name && f.index == index)
        .unwrap()
}

#[test]
fn legacy_edits_preserve_flags_padding_and_split_rpm_bytes() {
    let original = fixed();
    let mut s = Settings::parse(original.clone()).unwrap();
    let id = field(&s, "Switch to gas", None);
    assert_eq!(s.value(id), Some(1825.0));
    assert_eq!(
        s.value(field(&s, "Minimum gas temperature", None)),
        Some(-10.0)
    );
    assert_eq!(s.value(field(&s, "Switch delay", None)), Some(200.0));
    assert_eq!(s.value(field(&s, "Turbo", None)), Some(1.0));
    s.set(id, 2010.0).unwrap();
    s.set(field(&s, "Working pressure", None), 1.31).unwrap();
    s.set(field(&s, "Minimum gas temperature", None), -12.0)
        .unwrap();
    let mut want = original.clone();
    want[14] = 20;
    want[695] = 10;
    want[28] = 131;
    want[322] = (-12i8) as u8;
    assert_eq!(s.bytes(), want);
    assert_eq!(s.change_count(), 3);
    while s.can_undo() {
        s.undo();
    }
    assert_eq!(s.bytes(), original);
}

#[test]
fn modern_changes_round_trip_in_both_maps_and_leave_the_tail_alone() {
    let original = modern();
    let mut s = Settings::parse(original.clone()).unwrap();
    assert_eq!(s.firmware, Some((11, 2)));
    assert_eq!(
        s.value(field(&s, "Reducer switch temperature", None)),
        Some(42.0)
    );
    for (name, idx, v) in [
        ("Multiplier", 255, 1.31),
        ("RPM correction", 337, 0.82625),
        ("Temperature correction", 25, -2.0),
    ] {
        s.set(field(&s, name, Some(idx)), v).unwrap();
    }
    let copy = Settings::parse(s.bytes().to_vec()).unwrap();
    assert_eq!(
        copy.value(field(&copy, "Multiplier", Some(255))),
        Some(1.31)
    );
    assert_eq!(
        copy.value(field(&copy, "Temperature correction", Some(25))),
        Some(-2.0)
    );
    assert!(copy.bytes().ends_with(b"uninterpreted extension"));
    assert_eq!(
        original
            .iter()
            .zip(copy.bytes())
            .filter(|(a, b)| a != b)
            .count(),
        3
    );
    assert!(copy
        .export_csv()
        .contains("Multiplier,Multiplier,255,1.310000"));
    s.reset();
    assert_eq!(s.bytes(), original);
}

#[test]
fn decimal_endpoint_can_be_edited_and_undone() {
    let mut s = Settings::parse(fixed()).unwrap();
    let id = field(&s, "Multiplier", Some(0));
    s.set(id, 2.55).unwrap();
    s.set(id, 2.54).unwrap();
    s.undo();
    assert_eq!(s.value(id), Some(2.55));
    s.undo();
    assert_eq!(s.bytes(), fixed());
}

#[test]
fn invalid_inputs_or_edits_never_mutate_the_backup() {
    let mut s = Settings::parse(fixed()).unwrap();
    for (i, f) in s.fields().to_vec().iter().enumerate() {
        if f.group == Group::Identification {
            assert!(s.set(i, 0.0).is_err());
        }
        for v in [f64::NAN, f64::INFINITY, 999999.0] {
            assert!(s.set(i, v).is_err());
        }
    }
    assert!(s.set(field(&s, "Working pressure", None), 1.234).is_err());
    assert_eq!(s.bytes(), fixed());
    let mut bad = modern();
    bad[64..68].fill(255);
    assert!(Settings::parse(bad).is_err());
    for bytes in [fixed(), modern()] {
        for n in 0..bytes.len() - 23 {
            assert!(
                Settings::parse(bytes[..n].to_vec()).is_err(),
                "accepted {n} bytes"
            );
        }
        let mut bad = bytes;
        bad[1] = 0;
        assert!(Settings::parse(bad).is_err());
    }
}

#[test]
fn osc_summary_keeps_both_maps_and_separates_active_injector_counts() {
    let mut osc = vec![0; 527 + 2 * 185];
    osc[..11].copy_from_slice(b"\x09StagOscV2\0");
    osc[11] = 14;
    osc[15] = 53;
    osc[271] = 61;
    osc[528..530].copy_from_slice(&1500u16.to_le_bytes());
    osc[538] = 35;
    osc[554] = 41;
    osc[527 + 185 + 11] = 45;
    let r = stag_osc::inspect(osc.as_slice()).unwrap();
    assert_eq!(r.maps[0][0], 5.3);
    assert_eq!(r.maps[1][0], 6.1);
    assert!(r.maps_csv().contains("0,5.3,6.1,0.8\n"));
    assert_eq!(r.rpm, (0, 1500));
    assert_eq!(r.injectors[0].petrol_mean_ms, 4.0);
    assert_eq!(r.injectors[0].gas_count, 1);
    assert_eq!(r.injectors[0].gas_mean_ms, 4.1);
    assert_eq!(r.injectors[7].petrol_count, 0);
    osc.pop();
    assert!(stag_osc::inspect(osc.as_slice()).is_err());
}

#[test]
fn stepping_one_cell_changes_only_that_cell_and_undo_restores_every_byte() {
    for mut s in [Settings::demo(), Settings::parse(modern()).unwrap()] {
        let start = s.bytes().to_vec();
        let mut edited = 0;
        for i in 0..s.fields().len() {
            let f = &s.fields()[i];
            let Some((lo, hi)) = f.limits() else { continue };
            let old = s.value(i).unwrap();
            if !(lo..=hi).contains(&old) {
                assert!(s.set(i, lo).is_err());
                continue;
            }
            let step = f.step();
            let next = if old + step <= hi {
                old + step
            } else {
                old - step
            };
            s.set(i, next).unwrap();
            assert!(s.changed(i));
            assert_eq!(s.change_count(), 1);
            assert!((s.value(i).unwrap() - next).abs() < 1e-8);
            s.undo();
            assert_eq!(s.bytes(), &start);
            edited += 1;
        }
        assert!(edited > 650);
    }
}
