import os
import tempfile
from unittest.mock import patch

from prusa.link.printer_adapter import print_stats as module
from prusa.link.printer_adapter.print_stats import PrintStats

# Section H2, PrintStats: PrusaLink's own class (`printer_adapter/print_stats.py`, `171148ce`), one per
# case, with the module's `time` patched as `tests/test_print_stats.py` patches it (the case's times
# one after another, the last one again when they run out) and a bare model. After each operation:
# the result or the error (class and text), and the stats' data.
request = json.load(sys.stdin)
DIR = tempfile.mkdtemp()


class Model:
    pass


def run_case(number, case):
    times = list(case["times"])

    def clock():
        return times.pop(0) if len(times) > 1 else times[0]

    path = os.path.join(DIR, f"{number}.gcode")
    if case["file"] is not None:
        with open(path, "wb") as gcode:
            gcode.write(bytes.fromhex(case["file"]))
    steps = []
    with patch.object(module, "time", side_effect=clock):
        stats = PrintStats(Model())
        for op in case["ops"]:
            result = None
            try:
                if op[0] == "track":
                    stats.track_new_print(path, op[1])
                elif op[0] == "get_stats":
                    result = list(stats.get_stats(op[1]))
                elif op[0] == "end":
                    stats.end_time_segment()
                elif op[0] == "start":
                    stats.start_time_segment()
                elif op[0] == "reset":
                    stats.reset_stats()
                elif op[0] == "time_printing":
                    result = stats.get_time_printing()
                elif op[0] == "set":
                    setattr(stats.data, op[1], op[2])
            except Exception as exc:  # pylint: disable=broad-except
                result = [type(exc).__name__, str(exc).replace(path, "PATH")]
            steps.append([result, stats.data.dict()])
    return steps


print(json.dumps([run_case(number, case) for number, case in enumerate(request["cases"])]))
