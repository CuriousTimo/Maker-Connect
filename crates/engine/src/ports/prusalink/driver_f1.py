import enum
import types

from prusa.connect.printer.conditions import Condition
from prusa.link.const import PRINTER_TYPES
from prusa.link.printer_adapter import printer_polling as polling_module
from prusa.link.printer_adapter.auto_telemetry import AutoTelemetry
from prusa.link.printer_adapter.filesystem.sd_card import SDCard
from prusa.link.printer_adapter.job import Job
from prusa.link.printer_adapter.keepalive import Keepalive
from prusa.link.printer_adapter.print_stat_doubler import PrintStatDoubler
from prusa.link.printer_adapter.printer_polling import PrinterPolling
from prusa.link.printer_adapter.structures import regular_expressions as regexes
from prusa.link.printer_adapter.structures.model_classes import (
    PrintMode,
    PrintState,
    Telemetry,
)
from pydantic import BaseModel

# Section F1: PrusaLink's own PrinterPolling, AutoTelemetry, PrintStatDoubler and Keepalive, one
# per case, through a list of operations. The serial queue logs what is enqueued and answers each
# instruction with the case's next lines (matched with its capturing pattern, then confirmed),
# through the real helpers; the parser remembers its handlers by the name of their pattern; the
# telemetry passer and the printer log what is called on them; FW, ID, JOB_ID and SN are fresh
# conditions. PrinterPolling's item updater is not started: the operations call the gatherers,
# validators and `set_value` themselves. After each operation: the result or the error, the log
# since the last one, and the state.
request = json.load(sys.stdin)

NAMES = {getattr(regexes, name).pattern: name for name in (
    "TEMPERATURE_REGEX", "HEATING_REGEX", "HEATING_HOTEND_REGEX", "POSITION_REGEX", "FAN_REGEX",
    "PRINT_INFO_REGEX", "CONFIRMATION_REGEX", "SD_PRESENT_REGEX", "SD_EJECTED_REGEX")}

ITEMS = ["network_info", "printer_type", "firmware_version", "nozzle_diameter", "serial_number",
         "sheet_settings", "active_sheet", "mmu_connected", "mmu_version", "job_id", "print_mode",
         "mbl", "flash_air", "speed_multiplier", "flow_multiplier", "print_progress",
         "progress_broken", "time_remaining", "time_broken", "filament_change_in",
         "inaccurate_estimates", "print_state", "mixed_path", "byte_position",
         "progress_from_bytes", "sd_seconds_printing", "time_remaining_guesstimate",
         "total_filament", "total_print_time"]


def error(exc):
    return [type(exc).__name__, str(exc)]


def jsonable(value):
    if isinstance(value, enum.Enum):
        return jsonable(value.value)
    if isinstance(value, BaseModel):
        return jsonable(value.dict())
    if isinstance(value, (list, tuple)):
        return [jsonable(item) for item in value]
    if isinstance(value, dict):
        return {key: jsonable(item) for key, item in value.items()}
    return value


def run_case(case):
    log = []
    answers = []
    handlers = {}

    class Queue:
        def enqueue_one(self, instruction, to_front=False):
            log.append(["enqueue", instruction.message, to_front])
            instruction.sent()
            for line in (answers.pop(0) if answers else []):
                for regex in instruction.capturing_regexps:
                    match = regex.match(line)
                    if match is not None:
                        instruction.output_captured(object(), match)
            instruction.confirm(force=True)
            if case["module"] == "keepalive":
                module.quit_evt.set()
                module.wait_evt.set()

        def enqueue_list(self, instruction_list, to_front=False):
            for instruction in instruction_list:
                self.enqueue_one(instruction, to_front)

    class Parser:
        def add_decoupled_handler(self, regex, handler):
            name = NAMES[regex.pattern]
            log.append(["add", name])
            handlers[name] = handler

    class Passer:
        def set_telemetry(self, new_telemetry):
            log.append(["set_telemetry", new_telemetry.dict(exclude_none=True)])

        def reset_value(self, key_path):
            log.append(["reset_value", list(key_path)])

    def line(name, text):
        handlers[name](object(), getattr(regexes, name).match(text))

    def matches(name, lines):
        regex = getattr(regexes, name)
        return [regex.match(text) for text in lines]

    module = None
    if case["module"] == "polling":
        conditions = {name: Condition(name, name, priority=1)
                      for name in ("FW", "ID", "JOB_ID", "SN")}
        for name, condition in conditions.items():
            setattr(polling_module, name, condition)

        class Fs:
            @staticmethod
            def get(path):
                return None

        printer = types.SimpleNamespace(
            type=None, sn=None, fingerprint=None, firmware=None, network_info=None,
            nozzle_diameter=None, mbl=None, fs=Fs(), get_info=lambda: {},
            event_cb=lambda **kwargs: log.append(["send_info"]))
        model = types.SimpleNamespace(
            ip_updater=types.SimpleNamespace(
                local_ip=None, local_ip6=None, is_wireless=False, mac=None, ssid=None,
                hostname=None, username=None, digest=None),
            serial_adapter=types.SimpleNamespace(using_port=None),
            latest_telemetry=Telemetry())
        queue = Queue()
        Job._MCSingleton__instance = None
        job = Job(queue, model, printer)
        sd_card = SDCard(queue, Parser(), model)
        model.state_manager = types.SimpleNamespace(current_state=None)
        PrinterPolling._MCSingleton__instance = None
        module = PrinterPolling(queue, Parser(), printer, model, Passer(), job, sd_card)

        def state():
            items = {name: [jsonable(getattr(module, name).value),
                            getattr(module, name).valid] for name in ITEMS}
            return {"items": items,
                    "printer": {"type": jsonable(printer.type), "sn": printer.sn,
                                "fingerprint": printer.fingerprint,
                                "firmware": printer.firmware,
                                "nozzle_diameter": printer.nozzle_diameter,
                                "network_info": printer.network_info},
                    "conditions": {name: condition.state.name
                                   for name, condition in conditions.items()},
                    "job_id": model.job.job_id,
                    "is_flash_air": model.sd_card.is_flash_air}

    elif case["module"] == "auto":
        model = types.SimpleNamespace()
        module = AutoTelemetry(Parser(), Queue(), model, Passer())

        def state():
            return {}

    elif case["module"] == "doubler":
        class Polling:
            def print_info_handler(self, sender, found):
                log.append(["print_info", [[m.group("mode"), m.group("progress")]
                                           for m in found]])

        module = PrintStatDoubler(Parser(), Polling())

        def state():
            return {"matches": len(module.matches)}

    else:
        Keepalive._MCSingleton__instance = None
        module = Keepalive(Queue())

        def state():
            return {"mode": module.mode.value}

    def item_value(name, value):
        if name == "print_mode":
            return PrintMode(value)
        if name == "print_state":
            return None if value is None else PrintState(value)
        if name == "byte_position":
            return tuple(value)
        return value

    steps = [json.loads(json.dumps([None, log, state()]))]
    log.clear()
    for op in case["ops"]:
        kind = op[0]
        try:
            result = None
            if kind == "answer":
                answers.append(op[1])
            elif kind == "line":
                line(op[1], op[2])
            elif kind == "gather":
                result = jsonable(getattr(module, op[1])())
            elif kind == "validate":
                result = getattr(module, op[1])(item_value(op[2], op[3]))
            elif kind == "set":
                module.item_updater.set_value(getattr(module, op[1]), item_value(op[1], op[2]))
            elif kind == "print_info":
                module.print_info_handler(object(), matches("PRINT_INFO_REGEX", op[1]))
            elif kind == "printer_type":
                printer.type = None if op[1] is None else PRINTER_TYPES[op[1]]
            elif kind == "printer_sn":
                printer.sn = op[1]
            elif kind == "speed":
                model.latest_telemetry.speed = op[1]
            elif kind == "ip":
                for key, value in op[1].items():
                    setattr(model.ip_updater, key, value)
            elif kind == "port_sn":
                model.serial_adapter.using_port = None if op[1] is None \
                    else types.SimpleNamespace(sn=op[1])
            elif kind == "set_use_connect":
                module.set_use_connect(op[1])
            elif kind == "keepalive":
                module.quit_evt.clear()
                module._keepalive()
            else:
                getattr(module, kind)()
        except Exception as exc:  # pylint: disable=broad-except
            result = error(exc)
        steps.append(json.loads(json.dumps([result, log, state()])))  # a copy of this moment
        log.clear()
    return steps


print(json.dumps([run_case(case) for case in request["cases"]]))
