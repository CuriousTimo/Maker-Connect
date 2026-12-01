# Send to Silhouette (Maker Connect)

An Inkscape extension that sends a cut to a Silhouette cutter on a Maker Connect agent. It is a copy of
inkscape-silhouette `d3c97e4`'s `sendto_silhouette.py` and `.inx` (GPL-2.0, their copyright kept), with
`silhouette/Geometry.py`, `Strategy.py`, `StrategyMinTraveling.py`, `convert2dashes.py` and `read_dump.py`
unchanged. Changed only where it talks to the cutter: the values it gives `dev.setup()` and `dev.plot()`
go to the hub as a cut job (`.json`, `docs/design/prusa-sdk-extension.md` part 13), into the space's Files
and onto the cutter; the agent cuts it with `mc-silhouette`. No Bluetooth, no registration marks.

Install: copy `mc_sendto_silhouette.py`, `mc_sendto_silhouette.inx` and `silhouette/` into Inkscape's
user extensions folder (Edit → Preferences → System → User extensions). It needs Inkscape's own Python
(inkex) only; `Preview` also needs matplotlib, as theirs. On the Maker Connect tab: the hub's address, an
API token of the space (member) and the cutter's machine id. Dry run writes the job to the command file.

Checked: `scripts/silhouette-extension-check.py` (their extension and ours plus `mc-silhouette`, the same
bytes to the cutter for every example of theirs).
