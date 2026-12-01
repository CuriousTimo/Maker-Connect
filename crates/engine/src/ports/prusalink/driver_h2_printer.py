import os
import types
from unittest.mock import MagicMock, patch

from prusa.link.printer_adapter import file_printer as module
from prusa.link.printer_adapter import print_stats as stats_module
from prusa.link.printer_adapter.file_printer import FilePrinter
from prusa.link.serial.instruction import Instruction

# Section H2, FilePrinter: PrusaLink's own class (`printer_adapter/file_printer.py`, `171148ce`), one
# per case, made as the `printer` fixture of `tests/test_file_printer.py:14-38` makes it (`Thread`
# and `prctl_name` patched, the thread logged by its `args`, the thread's target run inline by the case's "run"), with PrusaLink's
# own PrintStats on a clock that counts up by the case's step. The serial queue logs each
# instruction and sends and confirms it at once, a checksummed one only after `hold` more
# checksummed ones; `sleep` runs the case's next ops (`stop_print` when there are none left).
# Every signal is logged. Per op: the result or the error, the log, and the state after.
request = json.load(sys.stdin)

SIGNALS = ("new_print_started_signal", "print_stopped_signal", "print_finished_signal",
           "time_printing_signal", "byte_position_signal", "layer_trigger_signal",
           "recovery_done_signal")


def run_case(case):
    log = []
    held = []
    on_enqueue = [list(item) for item in case["on_enqueue"]]
    on_sleep = list(case["on_sleep"])
    directory = case["dir"]
    os.makedirs(directory, exist_ok=True)
    for name in os.listdir(directory):
        os.remove(os.path.join(directory, name))
    clock = [case["start"]]

    def time():
        clock[0] += case["step"]
        return clock[0]

    class Queue:
        def enqueue_one(self, instruction, to_front=False):
            log.append(["enqueue", instruction.message, to_front, instruction.to_checksum])
            if instruction.to_checksum:
                for item in list(held):
                    item[1] -= 1
                    if item[1] < 0:
                        item[0].sent()
                        item[0].confirm()
                        held.remove(item)
                if case["hold"]:
                    held.append([instruction, case["hold"] - 1])
                else:
                    instruction.sent()
                    instruction.confirm()
            else:
                instruction.sent()
                instruction.confirm()
            for item in on_enqueue:
                if item[0] == instruction.message:
                    on_enqueue.remove(item)
                    for op in item[1]:
                        do(op)
                    break

        def reset_message_number(self):
            log.append(["reset_message_number"])

        def replenish_history(self, history):
            log.append(["replenish_history", list(history)])

        def flush_print_queue(self):
            log.append(["flush_print_queue"])

    def sleep(seconds):
        log.append(["sleep", seconds])
        ops = on_sleep.pop(0) if on_sleep else [["stop_print"]]
        for op in ops:
            do(op)

    def make_thread(target, name=None, args=(), daemon=None):
        log.append(["thread", list(args)])
        return MagicMock()

    cfg = types.SimpleNamespace(daemon=types.SimpleNamespace(
        power_panic_file=os.path.join(directory, "power_panic")))
    model = types.SimpleNamespace(
        job=types.SimpleNamespace(selected_file_path=case["connect_path"]),
        serial_adapter=types.SimpleNamespace(
            using_port=types.SimpleNamespace(is_rpi_port=case["rpi"])))
    parser = MagicMock()
    with patch.object(module, "Thread", side_effect=make_thread), \
            patch.object(module, "prctl_name"), \
            patch.object(module, "sleep", side_effect=sleep), \
            patch.object(stats_module, "time", side_effect=time):
        printer = FilePrinter(Queue(), parser, model, cfg)
        for name in SIGNALS:
            def receiver(sender, name=name, **kwargs):
                log.append(["signal", name, kwargs])
            setattr(printer, "_r_" + name, receiver)
            getattr(printer, name).connect(receiver)

        def path(name):
            return os.path.join(directory, name)

        def do(op):
            kind = op[0]
            if kind == "write":
                with open(path(op[1]), "wb") as file:
                    file.write(bytes.fromhex(op[2]))
            elif kind == "remove":
                os.remove(path(op[1]))
            elif kind == "print":
                printer.print(path(op[1]), op[2])
            elif kind == "run":
                printer._print(op[1])
            elif kind == "message_number":
                printer.serial_message_number_changed(op[1])
            elif kind == "write_file_stats":
                printer.write_file_stats(op[1], op[2], op[3])
            elif kind == "pp_exists":
                return printer.pp_exists
            elif kind == "read":
                if not os.path.exists(path(op[1])):
                    return None
                with open(path(op[1]), encoding="utf-8") as file:
                    return file.read()
            elif kind == "read_into_log":
                with open(path(op[1]), encoding="utf-8") as file:
                    log.append(["read", file.read()])
            elif kind in ("pause", "resume", "stop_print", "power_panic", "stop"):
                getattr(printer, kind)()
            else:
                raise ValueError(kind)
            return None

        steps = []
        for op in case["ops"]:
            result = None
            try:
                result = do(op)
            except Exception as exc:  # pylint: disable=broad-except
                result = [type(exc).__name__, str(exc)]
            data = printer.data
            state = {"printing": data.printing, "paused": data.paused,
                     "recovering": data.recovering, "was_stopped": data.was_stopped,
                     "power_panic": data.power_panic, "recovery_ready": data.recovery_ready,
                     "file_path": data.file_path, "pp_file_path": data.pp_file_path,
                     "enqueued": [i.message for i in data.enqueued],
                     "gcode_number": data.gcode_number,
                     "stats": printer.print_stats.data.dict()}
            steps.append(json.loads(json.dumps([result, log[:], state]).replace(directory, "DIR")))
            log.clear()
    FilePrinter._MCSingleton__instance = None
    return steps


print(json.dumps([run_case(case) for case in request["cases"]]))
