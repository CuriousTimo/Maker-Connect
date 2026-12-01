import enum

from prusa.connect.printer import Printer, const
from prusa.connect.printer.models import Sheet

# Section G1: the SDK's own `Printer` (`__init__.py`, `c0d7d233`), one per case, through a list of
# operations, with no socket: a WebSocket frame goes to `handle_ws_message` as `FakeWS.
# simulate_message` sends it (`tests/util.py:65-67`), and `command()` runs the accepted command as
# `loop` would. After each operation: the result or the error, what the printer queued (each
# payload with its class; the timestamp is not in a payload), and the state.
request = json.load(sys.stdin)

TYPES = {name: getattr(const.PrinterType, name) for name in ("I3MK3S", "I3MK3", "SL1")}


def error(exc):
    return [type(exc).__name__, str(exc)]


def jsonable(value):
    if isinstance(value, enum.Enum):
        return jsonable(value.value)
    if isinstance(value, (list, tuple)):
        return [jsonable(item) for item in value]
    if isinstance(value, dict):
        return {key: jsonable(item) for key, item in value.items()}
    return value


def drain(printer):
    out = []
    while not printer.queue.empty():
        item = printer.queue.get_nowait()
        out.append([type(item).__name__, jsonable(item.to_payload())])
    return out


def state(printer):
    return {
        "state": printer.state.value,
        "ready": printer.ready,
        "sn": printer.sn,
        "fingerprint": printer.fingerprint,
        "type": None if printer.type is None else printer.type.name,
        "is_initialised": printer.is_initialised(),
        "command_state": None if printer.command.state is None else printer.command.state.value,
        "command_last_state": printer.command.last_state.value,
        "command_id": printer.command.command_id,
    }


def run_case(case):
    printer = Printer(None if case["type"] is None else TYPES[case["type"]], case["sn"],
                      case["fingerprint"], mmu_supported=case.get("mmu_supported", True))
    if case.get("token"):
        printer.set_connection("http://server:8000", case["token"])
    steps = [json.loads(json.dumps([None, drain(printer), state(printer)]))]
    for op in case["ops"]:
        kind = op[0]
        result = None
        try:
            if kind == "frame":
                # websocket-client's `_callback` catches what the handler raises and calls
                # `PrinterWS._handle_error`, which logs it: nothing is queued, no result
                try:
                    printer.handle_ws_message(op[1])
                except Exception:  # pylint: disable=broad-except
                    pass
            elif kind == "run":
                printer.command()
            elif kind == "set_state":
                printer.set_state(const.State(op[1]), const.Source(op[2]), ready=op[3], **op[4])
            elif kind == "telemetry":
                printer.telemetry(timestamp=1.0, **op[1])
            elif kind == "event":
                printer.event_cb(const.Event(op[1]), const.Source(op[2]), command_id=op[3],
                                 **op[4])
            elif kind == "attr":
                value = op[2]
                if op[1] == "mmu_type":
                    value = None if value is None else const.MMUType(value)
                if op[1] == "sheet_settings":
                    value = [Sheet(**sheet) for sheet in value]
                setattr(printer, op[1], value)
            elif kind == "set_sn":
                printer.sn = op[1]
            elif kind == "set_fingerprint":
                printer.fingerprint = op[1]
            elif kind == "set_type":
                printer.type = TYPES[op[1]]
            elif kind == "set_connection":
                printer.set_connection(op[1], op[2])
            elif kind == "headers":
                headers = printer.make_headers(op[1])
                result = [[key, value] for key, value in headers.items()]
            elif kind == "get_info":
                result = jsonable(printer.get_info())
            elif kind == "connect_url":
                result = Printer.connect_url(op[1], op[2], op[3])
            else:
                raise ValueError(f"unknown operation {kind}")
        except Exception as exc:  # pylint: disable=broad-except
            result = error(exc)
        steps.append(json.loads(json.dumps([result, drain(printer), state(printer)])))
    return steps


print(json.dumps([run_case(case) for case in request["cases"]]))
