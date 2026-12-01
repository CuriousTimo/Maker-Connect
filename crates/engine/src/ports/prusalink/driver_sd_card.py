import types

from prusa.connect.printer.const import State
from prusa.link.printer_adapter.filesystem.sd_card import FileTreeParser, SDCard
from prusa.link.printer_adapter.structures import regular_expressions as regexes

# PrusaLink's own FileTreeParser and SDCard (`printer_adapter/filesystem/sd_card.py`, with
# `sdk_augmentation/file.py`'s SDFile) through a list of operations per case. The serial queue
# logs what is enqueued and answers each instruction with the case's next lines (matched with its
# capturing pattern, then confirmed), through the real helpers; the parser remembers its handlers
# by the name of their pattern; the five signals log. After each operation: the result or the
# error, the log since the last one, and the state (the card's data without its times).
request = json.load(sys.stdin)

NAMES = {getattr(regexes, name).pattern: name
         for name in ("SD_PRESENT_REGEX", "SD_EJECTED_REGEX")}


def error(exc):
    return [type(exc).__name__, str(exc)]


def tree(node):
    if node is None:
        return None
    return {"name": node.name, "is_dir": node.is_dir, "attrs": dict(node.attrs),
            "children": [tree(child) for child in node.children.values()]}


def parsed(parser):
    return {"tree": tree(parser.tree), "lfn_to_sfn": parser.lfn_to_sfn_paths,
            "sfn_to_lfn": parser.sfn_to_lfn_paths, "mixed_to_lfn": parser.mixed_to_lfn_paths}


def matches(lines):
    return [regexes.LFN_CAPTURE.match(line) for line in lines]


def run_case(case):
    log = []
    answers = []

    class Queue:
        def enqueue_one(self, instruction, to_front=False):
            log.append(["enqueue", instruction.message, to_front])
            instruction.sent()
            for line in (answers.pop(0) if answers else []):
                match = instruction.capturing_regexps[0].match(line)
                if match is not None:
                    instruction.output_captured(object(), match)
            instruction.confirm(force=True)

        def enqueue_list(self, instruction_list, to_front=False):
            for instruction in instruction_list:
                self.enqueue_one(instruction, to_front)

    handlers = {}

    class Parser:
        def add_decoupled_handler(self, regex, handler):
            name = NAMES[regex.pattern]
            log.append(["add", name])
            handlers[name] = handler

    model = types.SimpleNamespace(state_manager=types.SimpleNamespace(current_state=State.IDLE))
    card = SDCard(Queue(), Parser(), model)
    card.tree_updated_signal.connect(
        lambda sender, tree=None: log.append(["tree_updated", globals()["tree"](tree)]),
        weak=False)
    card.state_changed_signal.connect(
        lambda sender, sd_state: log.append(["state_changed", sd_state.value]), weak=False)
    card.sd_attached_signal.connect(
        lambda sender, files: log.append(["attached", globals()["tree"](files)]), weak=False)
    card.sd_detached_signal.connect(lambda sender: log.append(["detached"]), weak=False)
    card.menu_found_signal.connect(
        lambda *args, menu_sfn: log.append(["menu_found", menu_sfn]), weak=False)

    def state():
        data = card.data
        return {"sd_state": data.sd_state.value, "expecting_insertion": data.expecting_insertion,
                "invalidated": data.invalidated, "is_flash_air": data.is_flash_air,
                "files": tree(data.files), "lfn_to_sfn": data.lfn_to_sfn_paths,
                "sfn_to_lfn": data.sfn_to_lfn_paths, "mixed_to_lfn": data.mixed_to_lfn_paths}

    steps = [json.loads(json.dumps([None, log, state()]))]
    log.clear()
    for op in case["ops"]:
        kind = op[0]
        try:
            result = None
            if kind == "parse":
                result = parsed(FileTreeParser(matches(
                    ["Begin file list", *op[1], "End file list"])))
            elif kind == "parse_raw":
                result = parsed(FileTreeParser(matches(op[1])))
            elif kind == "answer":
                answers.append(op[1])
            elif kind == "update":
                card.update()
            elif kind == "decide_presence":
                card.decide_presence()
            elif kind == "line":
                regex = getattr(regexes, op[1])
                handlers[op[1]](object(), regex.match(op[2]))
            elif kind == "current_state":
                model.state_manager.current_state = State(op[1])
            elif kind == "set_flash_air":
                card.set_flash_air(op[1])
            elif kind == "invalidate":
                card.data.invalidated = True
        except Exception as exc:  # pylint: disable=broad-except
            result = error(exc)
        steps.append(json.loads(json.dumps([result, log, state()])))  # a copy of this moment
        log.clear()
    return steps


print(json.dumps([run_case(case) for case in request["cases"]]))
