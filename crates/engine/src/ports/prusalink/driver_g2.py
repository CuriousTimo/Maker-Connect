import enum
import types
from pathlib import Path
from unittest.mock import patch

from prusa.connect.printer.command import CommandRejected
from prusa.connect.printer.const import PrinterType, StorageType
from prusa.link.const import SD_STORAGE_NAME
from prusa.link.sdk_augmentation import printer as printer_module
from prusa.link.sdk_augmentation.file import SDFile
from prusa.link.sdk_augmentation.file_tree import file_to_dict_legacy
from prusa.link.sdk_augmentation.printer import MyPrinter

# Section G2: PrusaLink's own MyPrinter (`sdk_augmentation/printer.py`), one per case, made as the
# `printer` fixture of `tests/test_sdk_printer.py:30-39` makes it (LCDPrinter, Keepalive and Model
# `get_instance` and CommandHandler patched), with a token so the SDK queues events. After each
# operation: the result or the error (CommandRejected as its reason, anything else as its repr, as
# the SDK's `Command` reports them), the queued events, and the state (the nozzle diameter and each
# storage's tree as `file_to_dict_legacy`).
request = json.load(sys.stdin)


def jsonable(value):
    if isinstance(value, enum.Enum):
        return jsonable(value.value)
    if isinstance(value, (list, tuple)):
        return [jsonable(item) for item in value]
    if isinstance(value, dict):
        return {key: jsonable(item) for key, item in value.items()}
    return value


def tree(spec):
    root = SDFile(SD_STORAGE_NAME, is_dir=True)
    for kind, path, name, sfn, attrs in spec:
        add = root.add_directory if kind == "dir" else root.add_file
        add(path, name, sfn=sfn, **attrs)
    return root


def drain(printer):
    out = []
    while not printer.queue.empty():
        out.append(jsonable(printer.queue.get_nowait().to_payload()))
    return out


def state(printer):
    return {"nozzle_diameter": printer.nozzle_diameter,
            "trees": {name: file_to_dict_legacy(storage.tree)
                      for name, storage in printer.fs.storage_dict.items()}}


def run_case(case):
    with patch.object(printer_module.LCDPrinter, "get_instance"), \
            patch.object(printer_module.Keepalive, "get_instance"), \
            patch.object(printer_module.Model, "get_instance"), \
            patch.object(printer_module, "CommandHandler"):
        printer = MyPrinter(getattr(PrinterType, case["type"]), "CZPX1234X567XK89012")
    try:
        printer.set_connection("http://server:8000", "token")
        attached = None
        steps = [json.loads(json.dumps([None, drain(printer), state(printer)]))]
        for op in case["ops"]:
            kind = op[0]
            result = None
            try:
                if kind == "nozzle":
                    printer.nozzle_diameter = op[1]
                elif kind == "attach":
                    attached = tree(op[1])
                    printer.fs.attach(SD_STORAGE_NAME, attached, "", use_inotify=False,
                                      storage_type=StorageType(op[2]))
                elif kind == "get_info":
                    result = jsonable(printer.get_info())
                elif kind == "file_info":
                    result = jsonable(printer.get_file_info(types.SimpleNamespace(kwargs=op[1])))
                elif kind == "replace":
                    new = attached if op[2] == "same" else tree(op[2])
                    printer.replace_sd_tree(op[1], new)
                elif kind == "from_path":
                    result = jsonable(MyPrinter.from_path(Path(op[1]), op[2]))
                elif kind == "type_string":
                    result = printer.type_string
                else:
                    raise ValueError(f"unknown operation {kind}")
            except CommandRejected as exc:
                result = ["Rejected", str(exc)]
            except Exception as exc:  # pylint: disable=broad-except
                result = ["Failed", repr(exc)]
            steps.append(json.loads(json.dumps([result, drain(printer), state(printer)])))
        return steps
    finally:
        MyPrinter._MCSingleton__instance = None


print(json.dumps([run_case(case) for case in request["cases"]]))
