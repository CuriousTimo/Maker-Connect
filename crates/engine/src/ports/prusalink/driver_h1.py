import enum
import os
import types
from unittest.mock import patch

from blinker import Signal
from prusa.connect.printer.const import Source, State
from prusa.link.printer_adapter import command as command_module
from prusa.link.printer_adapter import command_handlers as handlers
from prusa.link.printer_adapter.structures import regular_expressions as regexes
from prusa.link.printer_adapter.structures.model_classes import JobState
from prusa.link.printer_adapter.structures.module_data_classes import JobData

# Section H1: PrusaLink's own commands (`printer_adapter/command_handlers.py`, `171148ce`), one per
# case, with the singletons a `Command` asks for replaced as `tests/test_command_handlers.py`'s
# `components` fixture replaces them, by fakes that log every call in order: the serial queue
# answers each instruction with the case's lines for its message (matched with its capturing
# pattern, then confirmed unless the case says not to), the parser fires a handler at once when
# its pattern is in the case's `fire`, the state manager sends `state_changed` for the case's
# `reach` when a G-code is enqueued. Per case: the result of `run_command()` or the error, the log,
# and the state after.
request = json.load(sys.stdin)

NAMES = {getattr(regexes, name).pattern: name for name in (
    "OPEN_RESULT_REGEX", "REJECTION_REGEX", "D3_OUTPUT_REGEX", "PRINTER_BOOT_REGEX",
    "RESET_ACTIVATED_REGEX", "RESET_DEACTIVATED_REGEX")}

COMMANDS = {name: getattr(handlers, name) for name in (
    "StopPrint", "PausePrint", "ResumePrint", "StartPrint", "ExecuteGcode", "SetValue",
    "LoadFilament", "UnloadFilament", "ResetPrinter", "JobInfo", "SetReady", "CancelReady",
    "RePrint", "DisableResets", "EnableResets", "PPRecovery")}


def jsonable(value):
    if isinstance(value, enum.Enum):
        return value.value
    if isinstance(value, dict):
        return {key: jsonable(item) for key, item in value.items()}
    return value


def states(mapping):
    return sorted([state.value, None if source is None else source.value]
                  for state, source in mapping.items())


def run_case(case):
    log = []
    model_case = case["model"]

    class Queue:
        def enqueue_one(self, instruction, to_front=False):
            log.append(["enqueue", instruction.message, to_front, instruction.to_checksum])
            instruction.sent()
            answer = case["answers"].get(instruction.message, {})
            for line in answer.get("lines", []):
                for regex in instruction.capturing_regexps:
                    match = regex.match(line)
                    if match is not None:
                        instruction.output_captured(object(), match)
            if answer.get("confirmed", True):
                instruction.confirm()
            for to_state in case["reach"].get(instruction.message, []):
                state_manager.state_changed_signal.send(
                    state_manager, from_state=State(case["state"]), to_state=State(to_state),
                    command_id=None, source=None, reason=None, ready=False)

        def enqueue_list(self, instruction_list, to_front=False):
            for instruction in instruction_list:
                self.enqueue_one(instruction, to_front)

        def set_message_number(self, number):
            log.append(["message_number", number])

    class Adapter:
        def enable_dtr_resets(self):
            log.append(["enable_dtr_resets"])

        def disable_dtr_resets(self):
            log.append(["disable_dtr_resets"])

        def reset_client(self):
            log.append(["reset_client"])

    class Parser:
        def add_decoupled_handler(self, regex, handler):
            log.append(["add", NAMES[regex.pattern]])
            if NAMES[regex.pattern] in case["fire"]:
                handler(object(), object())

        def remove_handler(self, regex, handler):
            log.append(["remove", NAMES[regex.pattern]])

    class StateManager:
        def __init__(self):
            self.state_changed_signal = Signal()

        def get_state(self):
            return State(case["state"])

        def expect_change(self, change):
            log.append(["expect", change.command_id, states(change.to_states),
                        states(change.from_states),
                        None if change.default_source is None else change.default_source.value,
                        change.reason, change.ready])

        def stop_expecting_change(self):
            log.append(["stop_expecting_change"])

        def printing(self):
            log.append(["printing"])

        def ready(self):
            log.append(["ready"])

        def idle(self):
            log.append(["idle"])

    class FilePrinter:
        pp_exists = case["pp_exists"]

        def stop_print(self):
            log.append(["stop_print"])

        def pause(self):
            log.append(["pause"])

        def print(self, os_path, from_gcode_number=None):
            log.append(["print", os_path, from_gcode_number])

    class Job:
        def set_file_path(self, path, path_incomplete, prepend_sd_storage):
            log.append(["set_file_path", path, path_incomplete, prepend_sd_storage])

        def get_job_info_data(self, for_connect=False):
            log.append(["get_job_info_data", for_connect])
            return {"for_connect": for_connect}

    # the power panic file and the file it names, as the `recovery` fixture writes them
    pp = case.get("pp")
    if pp is not None:
        os.makedirs(os.path.dirname(pp["path"]), exist_ok=True)
        with open(pp["path"], "w", encoding="utf-8") as pp_file:
            pp_file.write(pp["text"])
        if pp["gcode_exists"]:
            with open(pp["gcode_path"], "w", encoding="utf-8") as gcode:
                gcode.write("G28")
        elif os.path.exists(pp["gcode_path"]):
            os.remove(pp["gcode_path"])

    fs = types.SimpleNamespace(
        get=lambda path: object() if path in case["existing"] else None,
        get_os_path=lambda path: "/os" + path)
    job = model_case["job"]
    model = types.SimpleNamespace(
        state_manager=types.SimpleNamespace(
            current_state=State(model_case["current_state"]),
            base_state=State(model_case["base_state"]),
            printing_state=None if model_case["printing_state"] is None
            else State(model_case["printing_state"]),
            override_state=None if model_case["override_state"] is None
            else State(model_case["override_state"])),
        file_printer=types.SimpleNamespace(
            printing=model_case["printing"], recovering=model_case["recovering"],
            pp_file_path=model_case["pp_file_path"]),
        serial_adapter=types.SimpleNamespace(
            reset_disabling=model_case["reset_disabling"],
            resets_enabled=model_case["resets_enabled"],
            using_port=None if model_case["using_port"] is None
            else types.SimpleNamespace(is_rpi_port=model_case["using_port"])),
        job=JobData(job_id=job["job_id"], job_id_offset=0,
                    selected_file_path=job["selected_file_path"],
                    last_job_path=job["last_job_path"], job_state=JobState(job["job_state"])),
        sd_card=types.SimpleNamespace(lfn_to_sfn_paths=model_case["lfn_to_sfn_paths"]),
        latest_telemetry=types.SimpleNamespace(**model_case["telemetry"]))
    state_manager = StateManager()
    singletons = {
        "MonitoredSerialQueue": Queue(), "SerialAdapter": Adapter(),
        "ThreadedSerialParser": Parser(), "Model": model,
        "MyPrinter": types.SimpleNamespace(fs=fs), "StateManager": state_manager,
        "FilePrinter": FilePrinter(), "Job": Job()}
    patches = [patch.object(getattr(command_module, name), "get_instance", return_value=value)
               for name, value in singletons.items()]
    patches.append(patch.object(handlers.Model, "get_instance", return_value=model))
    for patcher in patches:
        patcher.start()
    try:
        name, *args = case["command"]
        kwargs = {"command_id": case["command_id"], "source": Source(case["source"])}
        result = None
        try:
            command = COMMANDS[name](*args, **kwargs)
            if "timeout" in case:
                command.timeout = case["timeout"]
            if case["quit"]:
                command.quit_evt.set()
            result = jsonable(command.run_command())
        except Exception as exc:  # pylint: disable=broad-except
            result = [type(exc).__name__, str(exc)]
    finally:
        for patcher in patches:
            patcher.stop()
    state = {"resets_enabled": model.serial_adapter.resets_enabled,
             "receivers": len(state_manager.state_changed_signal.receivers)}
    return [result, log, state]


print(json.dumps([run_case(case) for case in request["cases"]]))
