#!/usr/bin/env python3
"""Writes OctoPrint 2.0.2's default settings for the Marlin port
(crates/engine/src/ports/octoprint/default_settings.json), as OctoPrint builds them:
the core `Config().model_dump(by_alias=True, mode="json")` (`settings/__init__.py`), and the bundled
`serial_connector` plugin's defaults under `plugins.serial_connector` the way `PluginSettings`
places them (`plugin/__init__.py:413-416`: `{"plugins": {key: defaults}}`, `_config_version` None),
from its `get_settings_defaults` (`plugins/serial_connector/__init__.py:62-65`:
`SerialConfig().model_dump()`; here `mode="json"` so str-Enum values are their strings).
Run from the repository root with reference/.venv-octoprint-202/bin/python."""
import json, sys

sys.path.insert(0, "reference/OctoPrint-2.0.2/src")
from octoprint.plugins.serial_connector.config_schema import SerialConfig  # noqa: E402
from octoprint.schema.config import Config  # noqa: E402

OUT = "crates/engine/src/ports/octoprint/default_settings.json"
data = Config().model_dump(by_alias=True, mode="json")
serial = SerialConfig().model_dump(mode="json")
serial["_config_version"] = None
data.setdefault("plugins", {})["serial_connector"] = serial
with open(OUT, "w") as f:
    json.dump(data, f, indent=1, sort_keys=False)
    f.write("\n")
print(f"{len(data)} sections written to {OUT}")
