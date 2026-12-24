//! Whether two exports of one design are the same.
//!
//! The manufacturing files are compared byte by byte after the dates that
//! KiCad writes into them are taken out; [`normalized`] lists the places. Two
//! exports of a board as STEP differ in the order of their entities, so
//! [`geometry_problem`] compares what the files describe.

use std::collections::BTreeMap;

use serde_json::Value;

/// The files of one export, by name.
pub type Files = BTreeMap<String, Vec<u8>>;

/// How far apart the same coordinate of two bounding boxes may be, in
/// millimeters.
pub const BOX_TOLERANCE: f64 = 1e-6;

/// How far apart two volumes may be, as a part of the first.
pub const VOLUME_TOLERANCE: f64 = 1e-6;

/// The content of the file `name` without the dates that differ between two
/// exports: in a Gerber file, the date of the `TF.CreationDate` attribute and
/// of the comment that names KiCad; in a Gerber job file, the creation date in
/// its header. Any other file is compared as it is.
pub fn normalized(name: &str, content: &[u8]) -> Result<Vec<u8>, String> {
    if !name.ends_with(".gbr") && !name.ends_with(".gbrjob") {
        return Ok(content.to_vec());
    }
    let text = std::str::from_utf8(content).map_err(|_| format!("{name}: is not a text file"))?;
    if name.ends_with(".gbrjob") {
        let mut job: Value = serde_json::from_str(text)
            .map_err(|error| format!("{name}: is not valid JSON: {error}"))?;
        let date = job
            .pointer_mut("/Header/CreationDate")
            .ok_or_else(|| format!("{name}: has no creation date"))?;
        *date = Value::Null;
        return Ok(format!("{job:#}\n").into_bytes());
    }
    let lines: Vec<&str> = text
        .lines()
        .map(|line| {
            if line.starts_with("%TF.CreationDate,") {
                "%TF.CreationDate*%"
            } else if let Some((created, _)) = line
                .starts_with("G04 Created by KiCad")
                .then(|| line.split_once(" date "))
                .flatten()
            {
                created
            } else {
                line
            }
        })
        .collect();
    Ok(lines.join("\n").into_bytes())
}

/// Every difference between two exports of the same design.
pub fn differences(first: &Files, second: &Files) -> Result<Vec<String>, String> {
    let mut problems = Vec::new();
    for name in first.keys().filter(|name| !second.contains_key(*name)) {
        problems.push(format!("{name}: only the first export wrote it"));
    }
    for (name, content) in second {
        match first.get(name) {
            None => problems.push(format!("{name}: only the second export wrote it")),
            Some(before) if normalized(name, before)? != normalized(name, content)? => {
                problems.push(format!("{name}: differs between two exports"));
            }
            Some(_) => {}
        }
    }
    Ok(problems)
}

/// What a STEP file describes, in millimeters.
#[derive(Debug, Clone, PartialEq)]
pub struct Geometry {
    pub solids: u64,
    pub volume: f64,
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Geometry {
    /// Reads the output of `measure_step.py` for two files.
    pub fn pair(text: &str) -> Result<[Geometry; 2], String> {
        let json: Value = serde_json::from_str(text)
            .map_err(|error| format!("the measurements are not JSON: {error}"))?;
        let one = |index: usize| {
            Geometry::read(&json[index])
                .ok_or_else(|| format!("the measurements of file {} are incomplete", index + 1))
        };
        Ok([one(0)?, one(1)?])
    }

    fn read(json: &Value) -> Option<Geometry> {
        let point = |key: &str| {
            let numbers: Vec<f64> = json[key]
                .as_array()?
                .iter()
                .filter_map(Value::as_f64)
                .collect();
            <[f64; 3]>::try_from(numbers).ok()
        };
        Some(Geometry {
            solids: json["solids"].as_u64()?,
            volume: json["volume"].as_f64()?,
            min: point("min")?,
            max: point("max")?,
        })
    }

    /// The size of the bounding box, as text.
    pub fn size(&self) -> String {
        let sides: Vec<String> = (0..3)
            .map(|axis| format!("{:.3}", self.max[axis] - self.min[axis]))
            .collect();
        format!("{} mm", sides.join(" x "))
    }
}

/// Why two STEP files do not describe the same shape, or why the first
/// describes none.
pub fn geometry_problem(first: &Geometry, second: &Geometry) -> Option<String> {
    if first.solids == 0 || first.volume <= 0.0 {
        return Some("holds no solid".to_string());
    }
    if first.solids != second.solids {
        return Some(format!(
            "holds {} solids in one export and {} in the other",
            first.solids, second.solids
        ));
    }
    // Written so that a value that is not a number differs too.
    let same = |a: f64, b: f64, tolerance: f64| (a - b).abs() <= tolerance;
    if !same(first.volume, second.volume, first.volume * VOLUME_TOLERANCE) {
        return Some(format!(
            "has a volume of {} mm³ in one export and {} mm³ in the other",
            first.volume, second.volume
        ));
    }
    let corners = |geometry: &Geometry| geometry.min.into_iter().chain(geometry.max);
    let boxes = corners(first)
        .zip(corners(second))
        .all(|(a, b)| same(a, b, BOX_TOLERANCE));
    (!boxes).then(|| {
        format!(
            "has the bounding box {:?} to {:?} in one export and {:?} to {:?} in the other",
            first.min, first.max, second.min, second.max
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GERBER: &str = "%TF.GenerationSoftware,KiCad,Pcbnew,10.0.9*%\n%TF.CreationDate,2026-11-15T21:28:06+00:00*%\nG04 Created by KiCad (PCBNEW 10.0.9) date 2026-11-15 21:28:06*\nX1000Y1000D02*\nM02*\n";
    const JOB: &str = r#"{ "Header": { "GenerationSoftware": { "Version": "10.0.9" }, "CreationDate": "2026-11-15T21:28:06+00:00" }, "GeneralSpecs": { "LayerNumber": 4 } }"#;

    fn files(entries: &[(&str, &str)]) -> Files {
        entries
            .iter()
            .map(|(name, text)| (name.to_string(), text.as_bytes().to_vec()))
            .collect()
    }

    #[test]
    fn exports_that_differ_only_in_their_dates_are_the_same() {
        let later = |text: &str| text.replace("21:28:06", "21:28:09");
        let first = files(&[
            ("a.gbr", GERBER),
            ("a-job.gbrjob", JOB),
            ("bom.csv", "R1\n"),
        ]);
        let second = files(&[
            ("a.gbr", &later(GERBER)),
            ("a-job.gbrjob", &later(JOB)),
            ("bom.csv", "R1\n"),
        ]);
        assert_ne!(first, second);
        assert_eq!(differences(&first, &second), Ok(Vec::new()));
    }

    #[test]
    fn any_other_difference_is_found() {
        for (name, text, from, to) in [
            ("a.gbr", GERBER, "X1000Y1000", "X1000Y1001"),
            ("a.gbr", GERBER, "PCBNEW 10.0.9", "PCBNEW 10.0.8"),
            (
                "a-job.gbrjob",
                JOB,
                "\"LayerNumber\": 4",
                "\"LayerNumber\": 2",
            ),
            ("a.drl", "; 21:28:06\nT1\n", "21:28:06", "21:28:09"),
            ("bom.csv", "R1\n", "R1", "R2"),
        ] {
            let changed = text.replace(from, to);
            assert_ne!(changed, text, "{name}");
            assert_eq!(
                differences(&files(&[(name, text)]), &files(&[(name, &changed)])),
                Ok(vec![format!("{name}: differs between two exports")])
            );
        }
    }

    #[test]
    fn a_file_of_one_export_only_is_a_difference() {
        assert_eq!(
            differences(&files(&[("a.drl", "")]), &files(&[("b.drl", "")])),
            Ok(vec![
                "a.drl: only the first export wrote it".to_string(),
                "b.drl: only the second export wrote it".to_string()
            ])
        );
    }

    #[test]
    fn a_job_file_without_a_date_is_refused() {
        assert!(normalized("a-job.gbrjob", b"{}").is_err());
        assert!(normalized("a.gbr", &[0xff]).is_err());
    }

    fn geometry() -> Geometry {
        Geometry {
            solids: 3,
            volume: 420.5,
            min: [0.0, -15.0, 0.0],
            max: [20.0, 0.0, 10.1],
        }
    }

    #[test]
    fn reads_the_measurements_of_two_files() {
        let one =
            r#"{ "solids": 3, "volume": 420.5, "min": [0, -15.0, 0], "max": [20.0, 0, 10.1] }"#;
        assert_eq!(
            Geometry::pair(&format!("[{one}, {one}]")),
            Ok([geometry(), geometry()])
        );
        assert!(Geometry::pair(&format!("[{one}]")).is_err());
        assert!(Geometry::pair(&format!("[{one}, {{}}]")).is_err());
        assert_eq!(geometry().size(), "20.000 x 15.000 x 10.100 mm");
    }

    #[test]
    fn two_files_describe_the_same_shape_within_the_tolerance() {
        let mut other = geometry();
        other.volume *= 1.0 + VOLUME_TOLERANCE / 2.0;
        other.max[2] += BOX_TOLERANCE / 2.0;
        assert_eq!(geometry_problem(&geometry(), &other), None);
    }

    #[test]
    fn another_count_volume_or_box_is_another_shape() {
        type Change = fn(&mut Geometry);
        let changes: [(&str, Change); 4] = [
            ("solids", |other| other.solids = 2),
            ("volume", |other| other.volume += 0.01),
            ("bounding box", |other| other.max[2] += 0.001),
            ("bounding box", |other| other.min[0] = f64::NAN),
        ];
        for (what, change) in changes {
            let mut other = geometry();
            change(&mut other);
            let problem = geometry_problem(&geometry(), &other).expect("the shapes differ");
            assert!(problem.contains(what), "{what}: {problem}");
        }
    }

    #[test]
    fn a_file_without_a_solid_fails() {
        let mut none = geometry();
        none.solids = 0;
        assert_eq!(
            geometry_problem(&none, &none.clone()),
            Some("holds no solid".to_string())
        );
    }
}
