import types
from unittest.mock import patch

# `web/__init__.py` imports every page module, among them the camera and file pages with packages
# the test venv does not have; none of the code run here uses them.
STUB.update({'magic', 'numpy', 'turbojpeg'})

from prusa.connect.printer.const import State
from prusa.link.conditions import LinkError
from prusa.link.web import controls
from prusa.link.web.lib.core import app

# Section I: PrusaLink's own endpoints of `web/controls.py` (`171148ce`), past `check_api_digest`
# (`__wrapped__`), with `app.daemon` a fake that holds the state, the nozzle temperature and a serial
# queue that logs each instruction (message, to_checksum, to_front), as `tests/test_web_controls.py`
# watches `enqueue_instruction`. Per request: the status, or the error (a LinkError by its class,
# anything else by its class and text), and what was enqueued.
request = json.load(sys.stdin)

ENDPOINTS = {"printhead": controls.api_printhead, "tool": controls.api_tool,
             "bed": controls.api_bed}


class Queue:
    def __init__(self):
        self.log = []

    def enqueue_one(self, instruction, to_front=False):
        self.log.append([instruction.message, instruction.to_checksum, to_front])


def run(item):
    queue = Queue()
    prusa_link = types.SimpleNamespace(
        serial_queue=queue,
        model=types.SimpleNamespace(
            state_manager=types.SimpleNamespace(current_state=State(item["state"])),
            latest_telemetry=types.SimpleNamespace(temp_nozzle=item.get("temp_nozzle"))),
        printer=types.SimpleNamespace(state=State(item["state"])))
    req = types.SimpleNamespace(json=item["json"])
    with patch.object(app, "daemon", types.SimpleNamespace(prusa_link=prusa_link), create=True):
        try:
            result = ENDPOINTS[item["endpoint"]].__wrapped__(req).status_code
        except LinkError as exc:
            result = ["Link", type(exc).__name__]
        except Exception as exc:  # pylint: disable=broad-except
            result = [type(exc).__name__, str(exc)]
    return [result, queue.log]


print(json.dumps([run(item) for item in request["cases"]]))
