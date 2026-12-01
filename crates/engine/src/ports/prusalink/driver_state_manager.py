import types

from prusa.connect.printer.conditions import Condition, CondState
from prusa.connect.printer.const import Source, State
from prusa.link.printer_adapter import state_manager as module
from prusa.link.printer_adapter.state_manager import StateChange, StateManager
from prusa.link.printer_adapter.structures import regular_expressions as regexes

# PrusaLink's own StateManager through a list of operations per case, with what its tests patch
# (`tests/test_state_manager.py`): `Timer` logs and keeps its function (an operation fires the
# newest), `Thread` logs and keeps its target (an operation runs it), `monotonic` is the case's
# clock, `ERROR_REASON_TIMEOUT` is 0, `SERIAL` (with one child) and `HW` are fresh conditions, the
# parser remembers its handlers by the name of their pattern (an operation matches a line with the
# pattern, `pattern.match(line)`, and calls the newest handler of it). The four signals log.
# After each operation: the result or the error, the log since the last one, and the state.
request = json.load(sys.stdin)

NAMES = {getattr(regexes, name).pattern: name for name in (
    "BUSY_REGEX", "ATTENTION_REGEX", "PAUSED_REGEX", "RESUMED_REGEX", "CANCEL_REGEX",
    "ERROR_REGEX", "ERROR_REASON_REGEX", "ATTENTION_REASON_REGEX", "FAN_ERROR_REGEX",
    "TM_ERROR_CLEARED", "FAN_REGEX")}


def error(exc):
    return [type(exc).__name__, str(exc)]


def value(item):
    return None if item is None else item.value


def sources(states):
    return [[state.value, value(source)] for state, source in states.items()]


def change_state(change):
    if change is None:
        return None
    return {"to": sources(change.to_states), "from": sources(change.from_states),
            "command_id": change.command_id, "default_source": value(change.default_source),
            "reason": change.reason, "ready": change.ready}


def run_case(case):
    log = []
    clock = [0.0]
    timers = []
    threads = []
    module.monotonic = lambda: clock[0]
    module.ERROR_REASON_TIMEOUT = 0

    class Timer:
        def __init__(self, interval, function):
            self.function = function
            self.started = self.cancelled = False
            self.daemon = False
            timers.append(self)
            log.append(["timer", interval])

        def start(self):
            log.append(["timer_start", timers.index(self)])
            self.started = True

        def cancel(self):
            log.append(["timer_cancel", timers.index(self)])
            self.cancelled = True

        def is_alive(self):
            return self.started and not self.cancelled

    module.Timer = Timer

    class Thread:
        def __init__(self, target, daemon=None):
            self.target = target

        def start(self):
            log.append(["thread"])
            threads.append(self.target)

    module.Thread = Thread

    serial = Condition("Port", "Serial device does not exist", short_msg="No serial",
                       priority=570)
    child = Condition("RPIenabled", "RPi port is not enabled", parent=serial,
                      short_msg="RPi port off", priority=560)
    serial.state = CondState.OK
    child.state = CondState.OK
    hw = Condition("HW", "Firmware detected a hardware issue", priority=510)
    module.SERIAL = serial
    module.HW = hw

    handlers = []

    class Parser:
        def add_decoupled_handler(self, regex, handler):
            name = NAMES[regex.pattern]
            log.append(["add", name])
            handlers.append([name, handler])

        def remove_handler(self, regex, handler):
            name = NAMES[regex.pattern]
            log.append(["remove", name])
            for entry in handlers:
                if entry[0] == name and entry[1] == handler:
                    handlers.remove(entry)
                    break

    model = types.SimpleNamespace(
        file_printer=types.SimpleNamespace(printing=False),
        mmu_observer=types.SimpleNamespace(current_error_code=None))

    StateManager._MCSingleton__instance = None
    manager = StateManager(Parser(), model)
    manager.pre_state_change_signal.connect(
        lambda sender, command_id: log.append(["pre", command_id]), weak=False)
    manager.state_changed_signal.connect(
        lambda sender, from_state, to_state, command_id, source, reason, ready: log.append(
            ["changed", from_state.value, to_state.value, command_id, value(source), reason,
             ready]), weak=False)
    manager.post_state_change_signal.connect(lambda sender: log.append(["post"]), weak=False)
    manager.pause_signal.connect(lambda *args, **kwargs: log.append(["pause"]), weak=False)

    def state():
        data = manager.data
        return {
            "base_state": data.base_state.value, "printing_state": value(data.printing_state),
            "override_state": value(data.override_state), "last_state": data.last_state.value,
            "current_state": data.current_state.value,
            "state_history": [item.value for item in data.state_history],
            "awaiting_error_reason": data.awaiting_error_reason,
            "expected": change_state(manager.expected_state_change),
            "fan_error_name": manager.fan_error_name,
            "resuming_from_fan_error": manager.resuming_from_fan_error,
            "unsure_whether_printing": manager.unsure_whether_printing,
            "believe_not_printing": manager.believe_not_printing,
            "tm_ignore_pause": manager.tm_ignore_pause,
            "print_ended_at": manager.print_ended_at, "in_power_panic": manager.in_power_panic,
            "attention_timer_alive": manager.attention_clearing_timer.is_alive(),
            "hw": hw.state.name, "serial": serial.state.name,
        }

    def states(spec):
        return {State(state): None if source is None else Source(source)
                for state, source in spec}

    steps = [json.loads(json.dumps([None, log, state()]))]
    log.clear()
    for op in case["ops"]:
        kind = op[0]
        try:
            result = None
            if kind == "line":
                regex = getattr(regexes, op[1])
                handler = [entry for entry in handlers if entry[0] == op[1]][-1][1]
                handler(object(), regex.match(op[2]))
            elif kind == "expect":
                spec = op[1]
                manager.expect_change(StateChange(
                    command_id=spec["command_id"], to_states=states(spec["to"]),
                    from_states=states(spec["from"]),
                    default_source=None if spec["default_source"] is None
                    else Source(spec["default_source"]),
                    reason=spec["reason"], ready=spec["ready"]))
            elif kind == "fire_timer":
                timers[-1].function()
            elif kind == "run_thread":
                threads.pop(0)()
            elif kind == "clock":
                clock[0] = op[1]
            elif kind == "printing_file":
                model.file_printer.printing = op[1]
            elif kind == "mmu_error":
                model.mmu_observer.current_error_code = op[1]
            elif kind == "serial":
                serial.state = CondState[op[1]]
            elif kind == "child":
                child.state = CondState[op[1]]
            elif kind == "get_state":
                result = manager.get_state().value
            elif kind == "get_expected_source":
                result = value(manager.get_expected_source())
            elif kind == "is_expected":
                result = manager.is_expected()
            else:
                getattr(manager, kind)()
        except Exception as exc:  # pylint: disable=broad-except
            result = error(exc)
        steps.append(json.loads(json.dumps([result, log, state()])))  # a copy of this moment
        log.clear()
    return steps


print(json.dumps([run_case(case) for case in request["cases"]]))
