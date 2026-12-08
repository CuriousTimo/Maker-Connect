//! What a GRBL laser's `ALARM:X` means, shown beside the alarm on its machine page (owner,
//! 2026-12-08, item 4 of the comparison with other projects). Display only: nothing sent to the
//! laser changes.
//!
//! The one reference for lasers is the gnea/grbl wiki at `86e8ecd` (`docs/rules/drivers.md`,
//! "Lasers"): `reference/gnea-grbl-wiki/Grbl-v1.1-Interface.md:233`, "all alarm messages are sent
//! as  **`ALARM:X`**, where `X` is an alarm code", and the table at `:235-246`. Each text below is
//! that table's row, word for word; only the Markdown backticks of row 9 are left out. A code the
//! table does not have gets no text: the alarm is shown as it came, nothing is made up for it.

/// The rows of `Grbl-v1.1-Interface.md:237-246`.
const ALARMS: [(u32, &str); 10] = [
    (
        1,
        "Hard limit triggered. Machine position is likely lost due to sudden and immediate halt. Re-homing is highly recommended.",
    ),
    (
        2,
        "G-code motion target exceeds machine travel. Machine position safely retained. Alarm may be unlocked.",
    ),
    (
        3,
        "Reset while in motion. Grbl cannot guarantee position. Lost steps are likely. Re-homing is highly recommended.",
    ),
    (
        4,
        "Probe fail. The probe is not in the expected initial state before starting probe cycle, where G38.2 and G38.3 is not triggered and G38.4 and G38.5 is triggered.",
    ),
    (
        5,
        "Probe fail. Probe did not contact the workpiece within the programmed travel for G38.2 and G38.4.",
    ),
    (6, "Homing fail. Reset during active homing cycle."),
    (
        7,
        "Homing fail. Safety door was opened during active homing cycle.",
    ),
    (
        8,
        "Homing fail. Cycle failed to clear limit switch when pulling off. Try increasing pull-off setting or check wiring.",
    ),
    (
        9,
        "Homing fail. Could not find limit switch within search distance. Defined as 1.5 * max_travel on search and 5 * pulloff on locate phases.",
    ),
    (
        10,
        "Homing fail. On dual axis machines, could not find the second limit switch for self-squaring.",
    ),
];

/// The wiki's text for the alarm in `reason` (a refused command's or a job's reason, which holds
/// the laser's answer line, `ALARM:X`), if it has one.
pub fn meaning(reason: &str) -> Option<&'static str> {
    let at = reason.find("ALARM:")? + "ALARM:".len();
    let digits: String = reason[at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let code: u32 = digits.parse().ok()?;
    ALARMS
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, text)| *text)
}

/// The table as JSON (`{"1": "...", ...}`), for the machine page's script, which draws the same
/// lists as the server.
pub fn json() -> String {
    let map: serde_json::Map<String, serde_json::Value> = ALARMS
        .iter()
        .map(|(c, t)| (c.to_string(), serde_json::Value::from(*t)))
        .collect();
    serde_json::Value::Object(map).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_the_wikis_word_for_word() {
        let wiki = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../reference/gnea-grbl-wiki/Grbl-v1.1-Interface.md"
        ));
        // `reference/` is not in git: on a computer without it there is nothing to compare.
        let Ok(wiki) = wiki else { return };
        let rows: Vec<(u32, String)> = wiki
            .lines()
            .skip(236)
            .take(10)
            .map(|line| {
                let cells: Vec<&str> = line.split('|').map(str::trim).collect();
                let code = cells[1]
                    .trim_matches(|c| c == '*' || c == '`')
                    .parse()
                    .unwrap();
                (code, cells[2].replace('`', ""))
            })
            .collect();
        let ours: Vec<(u32, String)> = ALARMS.iter().map(|(c, t)| (*c, t.to_string())).collect();
        assert_eq!(ours, rows);
    }

    #[test]
    fn finds_the_code_in_a_reason() {
        assert_eq!(meaning("ALARM:3"), Some(ALARMS[2].1));
        assert_eq!(meaning("refused: ALARM:10 seen"), Some(ALARMS[9].1));
        assert_eq!(meaning("ALARM:11"), None);
        assert_eq!(meaning("error:9"), None);
        assert_eq!(meaning("ALARM:"), None);
    }
}
