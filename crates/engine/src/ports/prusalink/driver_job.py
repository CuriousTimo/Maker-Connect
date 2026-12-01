import types

from prusa.connect.printer.const import State
from prusa.link.printer_adapter.job import Job

# PrusaLink's own Job through a list of operations per case: the model's other modules
# (`sd_card.mixed_to_lfn_paths`, `file_printer.recovering`, `print_stats.has_inbuilt_stats`,
# `state_manager.current_state`) and the printer (`fs.get`, `mbl`) answer from the case's world,
# the serial queue logs what is enqueued (through the real `enqueue_instruction`), both signals
# log. After each operation: the result or the error, the log since the last one, and the job's
# data.
request = json.load(sys.stdin)


def error(exc):
    return [type(exc).__name__, str(exc)]


def run_case(case):
    world = case["world"]
    log = []

    class Queue:
        def enqueue_one(self, instruction, to_front=False):
            log.append(["enqueue", instruction.message, to_front])

        def enqueue_list(self, instruction_list, to_front=False):
            for instruction in instruction_list:
                self.enqueue_one(instruction, to_front)

    files = dict(world["files"])

    class Fs:
        @staticmethod
        def get(path):
            attrs = files.get(path)
            return None if attrs is None else types.SimpleNamespace(attrs=attrs)

    printer = types.SimpleNamespace(fs=Fs(), mbl=world["mbl"])
    model = types.SimpleNamespace(
        sd_card=types.SimpleNamespace(mixed_to_lfn_paths=dict(world["mixed"])),
        file_printer=types.SimpleNamespace(recovering=world["recovering"]),
        print_stats=types.SimpleNamespace(has_inbuilt_stats=world["inbuilt"]),
        state_manager=types.SimpleNamespace(current_state=State.IDLE),
    )

    Job._MCSingleton__instance = None
    job = Job(Queue(), model, printer)
    job.job_id_updated_signal.connect(
        lambda sender, job_id: log.append(["job_id_updated", job_id]), weak=False)
    job.job_info_updated_signal.connect(
        lambda sender: log.append(["job_info_updated"]), weak=False)

    def state():
        data = job.data
        return {
            "job_id": data.job_id, "job_id_offset": data.job_id_offset,
            "already_sent": data.already_sent, "job_start_cmd_id": data.job_start_cmd_id,
            "selected_file_path": data.selected_file_path,
            "selected_file_m_timestamp": data.selected_file_m_timestamp,
            "selected_file_size": data.selected_file_size,
            "printing_file_byte": data.printing_file_byte,
            "path_incomplete": data.path_incomplete, "from_sd": data.from_sd,
            "inbuilt_reporting": data.inbuilt_reporting, "last_job_path": data.last_job_path,
            "job_state": data.job_state.value,
        }

    steps = [json.loads(json.dumps([None, log, state()]))]
    log.clear()
    for op in case["ops"]:
        kind = op[0]
        try:
            result = None
            if kind == "file_opened":
                match = None if op[1] is None else types.SimpleNamespace(
                    group=lambda name, value=op[1]: value)
                job.file_opened(None, match)
            elif kind == "process_mixed_path":
                job.process_mixed_path(op[1])
            elif kind == "job_started":
                job.job_started(op[1])
            elif kind == "job_ended":
                job.job_ended()
            elif kind == "state_changed":
                job.state_changed(op[1])
            elif kind == "tick":
                job.tick()
            elif kind == "write":
                job.write()
            elif kind == "set_file_path":
                job.set_file_path(op[1], path_incomplete=op[2], prepend_sd_storage=op[3])
            elif kind == "update_last_job_path":
                job.update_last_job_path()
            elif kind == "get_job_info_data":
                result = job.get_job_info_data(for_connect=op[1])
            elif kind == "progress_broken":
                job.progress_broken(op[1])
            elif kind == "file_position":
                job.file_position(current=op[1], total=op[2])
            elif kind == "job_info_updated":
                job.job_info_updated()
            elif kind == "select_file":
                job.select_file(op[1])
            elif kind == "deselect_file":
                job.deselect_file()
            elif kind == "job_id_from_eeprom":
                job.job_id_from_eeprom(op[1])
            elif kind == "current_state":
                model.state_manager.current_state = State(op[1])
            elif kind == "recovering":
                model.file_printer.recovering = op[1]
            elif kind == "mbl":
                printer.mbl = op[1]
            elif kind == "file":
                files[op[1]] = op[2]
            elif kind == "set":
                setattr(job.data, op[1], op[2])
        except Exception as exc:  # pylint: disable=broad-except
            result = error(exc)
        steps.append(json.loads(json.dumps([result, log, state()])))  # a copy of this moment
        log.clear()
    return steps


print(json.dumps([run_case(case) for case in request["cases"]]))
