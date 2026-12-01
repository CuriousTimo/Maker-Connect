import types

from prusa.connect.printer.const import State
from prusa.link.printer_adapter import special_commands as special_module
from prusa.link.printer_adapter import telemetry_passer as passer_module
from prusa.link.printer_adapter.command import CommandFailed
from prusa.link.printer_adapter.mmu_observer import MMUObserver
from prusa.link.printer_adapter.special_commands import SpecialCommands
from prusa.link.printer_adapter.structures import regular_expressions as regexes
from prusa.link.printer_adapter.structures.model_classes import Telemetry
from prusa.link.printer_adapter.telemetry_passer import TelemetryPasser

# Section F2: PrusaLink's own SpecialCommands, MMUObserver and TelemetryPasser, one per case,
# through a list of operations. The parser remembers its handlers by the name of their pattern
# (an operation matches a line with it, `pattern.match(line)`, and calls the handler); the command
# queue, the telemetry passer of the MMU observer and the printers log what is called on them;
# `Settings.instance` and the printer's flags answer from the case. After each operation: the
# result or the error, the log since the last one, and the module's state.
request = json.load(sys.stdin)

NAMES = {getattr(regexes, name).pattern: name for name in (
    "OPEN_RESULT_REGEX", "START_PRINT_REGEX", "PRINT_DONE_REGEX", "MMU_PROGRESS_REGEX",
    "MMU_SLOT_REGEX", "MMU_Q0_RESPONSE_REGEX", "MMU_Q0_REGEX")}


def error(exc):
    return [type(exc).__name__, str(exc)]


def telemetry(value):
    return value.dict(exclude_none=True)


def run_case(case):
    log = []
    handlers = {}
    world = dict(case.get("world", {}))

    class Parser:
        def add_decoupled_handler(self, regex, handler):
            name = NAMES[regex.pattern]
            log.append(["add", name])
            handlers[name] = handler

    def line(name, text):
        handlers[name](object(), getattr(regexes, name).match(text))

    if case["module"] == "special":
        class Queue:
            def do_command(self, command):
                log.append(["do_command", type(command).__name__])
                if world.get("fail"):
                    raise CommandFailed("failed")

        special_module.InterestingLogRotator = types.SimpleNamespace(trigger=lambda reason: None)
        module = SpecialCommands(Parser(), Queue())
        module.open_result_signal.connect(
            lambda *args, match: log.append(["open_result", match.group("sdn_lfn")]), weak=False)
        module.start_print_signal.connect(
            lambda *args, match: log.append(["start_print"]), weak=False)
        module.print_done_signal.connect(
            lambda *args, match: log.append(["print_done"]), weak=False)

        def state():
            current = None if module.current is None else module.current.__name__
            return {"menu_folder_sfn": module.menu_folder_sfn, "current": current}

    elif case["module"] == "mmu":
        class Passer:
            def set_telemetry(self, new_telemetry):
                log.append(["set_telemetry", telemetry(new_telemetry)])

        printer = types.SimpleNamespace(
            event_cb=lambda event, source, **kwargs: log.append(
                ["event", event.value, source.value, kwargs]))
        model = types.SimpleNamespace()
        module = MMUObserver(Parser(), model, printer, Passer())
        module.error_changed_signal.connect(
            lambda *args, **kwargs: log.append(["error_changed"]), weak=False)

        def state():
            return {"current_error_code": module.data.current_error_code}

    else:
        settings = types.SimpleNamespace(
            use_connect=lambda: world["use_connect"],
            is_wizard_needed=lambda: world["wizard_needed"])
        passer_module.Settings = types.SimpleNamespace(instance=settings)
        printer = types.SimpleNamespace(
            is_initialised=lambda: world["initialised"],
            queue=types.SimpleNamespace(qsize=lambda: world["qsize"]),
            telemetry=lambda **kwargs: log.append(["telemetry", kwargs]))
        printer.mmu_enabled = world["mmu_enabled"]
        model = types.SimpleNamespace(
            state_manager=types.SimpleNamespace(current_state=State.IDLE))
        TelemetryPasser._MCSingleton__instance = None
        module = TelemetryPasser(model, printer)

        def state():
            return {"last_sent": module._last_sent, "to_send": module._to_send,
                    "active_filters": sorted(item.value for item in module._active_filters),
                    "latest_full": telemetry(module._latest_full),
                    "latest": telemetry(model.latest_telemetry),
                    "telemetry_interval": module.telemetry_interval,
                    "sleeping": module.sleeping}

    steps = [json.loads(json.dumps([None, log, state()]))]
    log.clear()
    for op in case["ops"]:
        kind = op[0]
        try:
            result = None
            if kind == "line":
                line(op[1], op[2])
            elif kind == "menu_found":
                module.menu_folder_found(None, op[1])
            elif kind == "menu_gone":
                module.menu_folder_gone(None)
            elif kind == "expire":
                module.detected_at = 0
            elif kind == "world":
                world[op[1]] = op[2]
                if op[1] == "mmu_enabled":
                    printer.mmu_enabled = op[2]
            elif kind == "current_state":
                model.state_manager.current_state = State(op[1])
            elif kind == "set_telemetry":
                module.set_telemetry(Telemetry(**op[1]))
            elif kind == "reset_value":
                module.reset_value(tuple(op[1]))
            elif kind == "update":
                module._update()
            else:
                getattr(module, kind)()
        except Exception as exc:  # pylint: disable=broad-except
            result = error(exc)
        # a copy of this moment: the module's own dicts change in place later
        steps.append(json.loads(json.dumps([result, log, state()])))
        log.clear()
    return steps


print(json.dumps([run_case(case) for case in request["cases"]]))
