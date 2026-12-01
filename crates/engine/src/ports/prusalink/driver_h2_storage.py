import os
import types
from unittest.mock import patch

from prusa.link.printer_adapter.filesystem import storage as module
from prusa.link.printer_adapter.filesystem.storage import FolderStorage, Storage

# Section H2, FolderStorage: PrusaLink's own class (`printer_adapter/filesystem/storage.py`,
# `171148ce`), one per case, with `BLACKLISTED_PATHS` patched as `tests/test_storage.py` patches it
# (the test folders are under `/tmp`). Per op: the result or the error, the signals in order, and
# the storage's data (sets sorted). Also the static blacklist functions on their own.
request = json.load(sys.stdin)


def state(storage):
    data = storage.data
    return {"blacklisted_paths": data.blacklisted_paths,
            "blacklisted_names": data.blacklisted_names,
            "configured_storage": sorted(data.configured_storage),
            "attached_set": sorted(data.attached_set)}


def run_case(case):
    log = []
    root = case["root"]
    steps = []
    with patch.object(module, "BLACKLISTED_PATHS", case["blacklist"]):
        model = types.SimpleNamespace()
        cfg = types.SimpleNamespace(printer=types.SimpleNamespace(
            directory=case["directory"].replace("ROOT", root)))
        try:
            storage = FolderStorage(model, cfg)
        except Exception as exc:  # pylint: disable=broad-except
            return [[[type(exc).__name__, str(exc).replace(root, "ROOT")], [], None]]
        storage.attached_signal.connect(
            lambda sender, path: log.append(["attached", path]), weak=False)
        storage.detached_signal.connect(
            lambda sender, path: log.append(["detached", path]), weak=False)
        steps.append(json.loads(json.dumps([None, [], state(storage)]).replace(root, "ROOT")))
        for op in case["ops"]:
            result = None
            try:
                path = os.path.join(root, op[1]) if len(op) > 1 else None
                if op[0] == "update":
                    storage.update()
                elif op[0] == "rmdir":
                    os.rmdir(path)
                elif op[0] == "file":
                    open(path, "w", encoding="utf-8").close()
                elif op[0] == "remove":
                    os.remove(path)
                elif op[0] == "chmod":
                    os.chmod(path, int(op[2], 8))
                elif op[0] == "exists":
                    result = os.path.isdir(path)
            except Exception as exc:  # pylint: disable=broad-except
                result = [type(exc).__name__, str(exc)]
            steps.append(json.loads(json.dumps([result, log[:], state(storage)])
                                    .replace(root, "ROOT")))
            log.clear()
    return steps


statics = [[Storage.is_path_blacklisted(c, b), Storage.is_name_blacklisted(c, b),
            Storage.filter_blacklisted_paths([c, c + "/x"], b),
            Storage.filter_blacklisted_names([c, "/a/" + c], b)]
           for c, b in request["statics"]]
print(json.dumps([[run_case(case) for case in request["cases"]], statics]))
