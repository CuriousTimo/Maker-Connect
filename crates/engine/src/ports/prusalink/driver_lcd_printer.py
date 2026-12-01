import enum
import types

from prusa.connect.printer.conditions import API, HTTP, INTERNET, TOKEN, Condition, CondState
from prusa.connect.printer.const import State, TransferType
from prusa.connect.printer.download import Transfer
from prusa.link import conditions as link_conditions
from prusa.link.config import Settings
from prusa.link.printer_adapter import lcd_printer as lcd_module
from prusa.link.printer_adapter.lcd_printer import LCDPrinter
from prusa.link.printer_adapter.structures import carousel as carousel_module
from prusa.link.printer_adapter.structures.carousel import LCDLine
from prusa.link.printer_adapter.structures.model_classes import JobState

# Section L: PrusaLink's own `LCDPrinter` (`printer_adapter/lcd_printer.py`, `171148ce`), one per
# case (its singleton let go between cases), not started: `time` of the module and of the carousel
# a clock the case sets; the model a namespace of the parts it reads; the printer a namespace with
# the SDK's own `Transfer`; the settings PrusaLink's own `Settings` of the case's file; the
# conditions PrusaLink's and the SDK's own, all set OK at the start. The serial queue logs each
# instruction and confirms it. `tick` runs the body of `_lcd_printer`'s loop without its wait.
# Per op: the result or the error, and the state (the carousel, the screens with their
# conditions as text, the times, `ignore`, `current_line`, the event queue, the log).
request = json.load(sys.stdin)
NOW = [0.0]
lcd_module.time = lambda: NOW[0]
carousel_module.time = lambda: NOW[0]
CONDITIONS = {name: getattr(link_conditions, name) for name in (
    "ROOT_COND", "DEVICE", "PHY", "LAN", "SERIAL", "RPI_ENABLED", "ID", "UPGRADED", "FW", "SN",
    "JOB_ID", "HW")}
CONDITIONS.update({"INTERNET": INTERNET, "HTTP": HTTP, "TOKEN": TOKEN, "API": API})


def text(value):
    """A screen's condition value as text (difference 8 of `link_lcd_printer.rs`)"""
    if value is None:
        return "None"
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, CondState):
        return value.name
    if isinstance(value, Condition):
        return value.name
    if isinstance(value, enum.Enum):
        return value.value
    return str(value)


def line_json(line):
    if line is None:
        return None
    return [line.text, line.delay, line.chime_gcode, line.resets_idle, line.ends_at]


def run_case(case):
    NOW[0] = case["start"]
    for condition in CONDITIONS.values():
        condition.state = CondState.OK
    link_conditions.use_connect_errors(case["use_connect"])
    log = []

    class Queue:
        def enqueue_one(self, instruction, to_front=False):
            log.append([instruction.message, to_front, instruction.to_checksum])
            instruction.sent()
            instruction.confirm()

    model = types.SimpleNamespace(
        job=types.SimpleNamespace(job_state=JobState.IDLE, selected_file_path=None),
        file_printer=types.SimpleNamespace(recovering=False, recovery_ready=False),
        state_manager=types.SimpleNamespace(current_state=State.IDLE),
        ip_updater=types.SimpleNamespace(local_ip=None),
        latest_telemetry=types.SimpleNamespace(speed=None))
    printer = types.SimpleNamespace(transfer=Transfer())
    Settings.instance = None
    settings = Settings(case["settings"])
    LCDPrinter._MCSingleton__instance = None  # pylint: disable=protected-access
    lcd = LCDPrinter(Queue(), model, settings, printer, case["printer_number"])
    screens = [lcd.print_screen, lcd.wizard_screen, lcd.wait_screen, lcd.error_screen,
               lcd.upload_screen, lcd.ready_screen, lcd.idle_screen, lcd.recovery_screen]
    index = {id(s): i for i, s in enumerate(screens)}

    def ids(items):
        return sorted(index[id(s)] for s in items)

    def tick():
        if not lcd.event_queue.empty():
            handler = lcd.event_queue.get()
            handler()
        lcd.whats_going_on()
        if lcd.should_advance_carousel():
            lcd.current_line = lcd.carousel.get_next()
            if lcd.current_line is not None:
                lcd._print(lcd.current_line)  # pylint: disable=protected-access

    steps = []
    for op in case["ops"]:
        name, *args = op
        result = None
        try:
            if name == "now":
                NOW[0] = args[0]
            elif name == "model":
                for key, value in args[0].items():
                    if key == "job_state":
                        model.job.job_state = JobState(value)
                    elif key == "selected_file_path":
                        model.job.selected_file_path = value
                    elif key in ("recovering", "recovery_ready"):
                        setattr(model.file_printer, key, value)
                    elif key == "current_state":
                        model.state_manager.current_state = State(value)
                    elif key == "local_ip":
                        model.ip_updater.local_ip = value
                    elif key == "speed":
                        model.latest_telemetry.speed = value
            elif name == "cond":
                CONDITIONS[args[0]].state = CondState[args[1]]
            elif name == "transfer":
                transfer = printer.transfer
                transfer.type = TransferType(args[0])
                transfer.size = args[1]
                transfer.transferred = args[2]
            elif name == "whats_going_on":
                lcd.whats_going_on()
            elif name == "tick":
                tick()
            elif name == "should_advance":
                result = lcd.should_advance_carousel()
            elif name == "wait_interval":
                result = lcd.get_wait_interval()
            elif name == "lcd_updated":
                lcd.lcd_updated(object(), object())
            elif name == "print_message":
                lcd.print_message(LCDLine(args[0]))
            elif name == "reset_error_grace":
                lcd.reset_error_grace()
            elif name == "progress":
                # pylint: disable=protected-access
                result = lcd._get_progress_graphic(args[0], TransferType(args[1]))
            elif name == "print":
                # pylint: disable=protected-access
                lcd._print(LCDLine(args[0], delay=args[1], resets_idle=args[2],
                                   chime_gcode=args[3]))
        except Exception as exc:  # pylint: disable=broad-except
            result = [type(exc).__name__, str(exc)]
        carousel = lcd.carousel
        current = carousel.current_screen
        steps.append([result, {
            "enabled": ids(carousel.enabled_screens),
            "active_set": ids(carousel.active_set),
            "active_screens": [index[id(s)] for s in carousel.active_screens],
            "current": None if current is None else index[id(current)],
            "to_rewind": carousel.to_rewind,
            "messages": [line_json(m) for m in carousel.messages],
            "screens": [[s.text, s.changed, s.priority, s.to_chime, s.scroll_delay,
                         s.first_line_extra, s.scroll_amount, s.last_line_extra,
                         {k: text(v) for k, v in s.conditions.items()}] for s in screens],
            "ignore_errors_to": lcd.ignore_errors_to,
            "network_error_at": lcd.network_error_at,
            "fw_msg_end_at": lcd.fw_msg_end_at,
            "idle_from": lcd.idle_from,
            "ignore": lcd.ignore,
            "current_line": line_json(lcd.current_line),
            "events": lcd.event_queue.qsize(),
            "notified": lcd.notiff_event.is_set(),
            "log": log[:]}])
        log.clear()
    return steps


print(json.dumps([run_case(case) for case in request["cases"]]))
