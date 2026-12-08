use super::*;

/// Its MMU as the printer says it: the slot in use (1-based, as on its screen) and what
/// it is doing.
fn mmu_text(t: Option<&maker_connect_protocol::Telemetry>) -> Option<String> {
    let t = t?;
    match (t.mmu_slot, t.mmu_doing.as_deref()) {
        (None, None) => None,
        (slot, doing) => Some(
            [
                slot.map(|s| format!("slot {}", s + 1)),
                doing.map(str::to_owned),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · "),
        ),
    }
}

/// A row the script keeps live; `–` while unknown.
fn live_row(label: &str, key: &str, value: Option<String>) -> String {
    format!(
        r#"<dt>{label}</dt><dd data-live="{key}">{}</dd>"#,
        escape(value.as_deref().unwrap_or("–"))
    )
}

pub(super) fn telemetry_tab(machine: &Machine) -> String {
    let t = machine.telemetry.as_ref().filter(|_| machine.online);
    // What was sent from the hub, and how it went (Prusa Connect's History tab).
    let sent = if store::takes_commands(&machine.link) {
        card(
            "Commands",
            "Sent from here, newest last; each with how it went",
            &format!(
                r#"<ol class="commands" data-commands>{}</ol>"#,
                commands(machine)
            ),
        )
    } else {
        String::new()
    };
    let percent = |v: Option<f32>| v.map(|v| format!("{v} %"));
    let motion = [
        live_row(
            "Position",
            "position",
            t.and_then(|t| t.position_mm).map(|p| {
                let axis = |v: Option<f32>| v.map_or("–".to_owned(), |v| format!("{v:.1}"));
                format!("{} · {} · {} mm", axis(p[0]), axis(p[1]), axis(p[2]))
            }),
        ),
        live_row("Speed", "speed", percent(t.and_then(|t| t.speed_percent))),
    ]
    .concat();
    if !heats(machine) {
        return format!(
            r#"<div class="tiles">{}</div><div class="grid-2">{}</div>{sent}"#,
            position_tiles(machine),
            card("Motion", "", &format!(r#"<dl class="kv">{motion}</dl>"#))
        );
    }
    let printing = [
        live_row("Flow", "flow", percent(t.and_then(|t| t.flow_percent))),
        live_row("Material", "material", t.and_then(|t| t.material.clone())),
        live_row("Sheet", "sheet", t.and_then(|t| t.sheet.clone())),
        live_row("Mode", "print_mode", t.and_then(|t| t.print_mode.clone())),
        live_row(
            "SD card",
            "sd_card",
            t.and_then(|t| t.sd_card).map(|i| {
                if i {
                    "in".to_owned()
                } else {
                    "none".to_owned()
                }
            }),
        ),
        live_row("MMU", "mmu", mmu_text(t)),
        live_row("Doing", "doing", t.and_then(|t| t.doing.clone())),
    ]
    .concat();
    let chart = r#"<div class="card chart-card">
  <div class="card-head">
    <div><h3>Temperatures</h3><p class="card-sub">The last 2 hours, live · targets dashed</p></div>
    <button type="button" class="ghost" data-table-toggle aria-pressed="false">Table</button>
  </div>
  <div class="legend"><span><i class="key key-nozzle"></i>Nozzle</span><span><i class="key key-bed"></i>Bed</span><span><i class="key key-target"></i>Target</span></div>
  <div class="plot">
    <svg id="chart" role="img" aria-label="Nozzle and bed temperature over the last 2 hours"></svg>
    <div id="tip" class="tip" hidden></div>
  </div>
  <div class="table-wrap" data-table hidden></div>
</div>
<div class="card chart-card">
  <div class="card-head">
    <div><h3>Fans</h3><p class="card-sub">The last 2 hours, live · where the machine tells them</p></div>
  </div>
  <div class="legend"><span><i class="key key-print-fan"></i>Print fan</span><span><i class="key key-hotend-fan"></i>Hotend fan</span></div>
  <div class="plot">
    <svg id="fanchart" role="img" aria-label="Print fan and hotend fan speed over the last 2 hours"></svg>
    <div id="fantip" class="tip" hidden></div>
  </div>
</div>"#;
    format!(
        // The heaters' and fans' tiles are in Overview's Live card.
        r#"{chart}
<div class="grid-2">{}{}</div>{sent}"#,
        card("Motion", "", &format!(r#"<dl class="kv">{motion}</dl>"#)),
        card(
            "Printing",
            "",
            &format!(r#"<dl class="kv">{printing}</dl>"#)
        ),
    )
}
