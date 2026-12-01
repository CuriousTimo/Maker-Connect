from prusa.link.printer_adapter.structures import carousel as carousel_module
from prusa.link.printer_adapter.structures.carousel import Carousel, LCDLine, Screen

# Section L: PrusaLink's own `structures/carousel.py` (`171148ce`), `time` patched as a counter the
# case sets. Per case: screens made with their arguments (a screen by its index), then operations;
# per operation the line returned (or None) and the carousel's state.
request = json.load(sys.stdin)
NOW = [0.0]
carousel_module.time = lambda: NOW[0]


def line_json(line):
    if line is None:
        return None
    return [line.text, line.delay, line.chime_gcode, line.resets_idle, line.ends_at]


def run_case(case):
    NOW[0] = 0.0
    screens = [Screen(resets_idle=s[0], chime_gcode=s[1], order=s[2]) for s in case["screens"]]
    carousel = Carousel(screens)
    index = {id(s): i for i, s in enumerate(screens)}

    def ids(items):
        return sorted(index[id(s)] for s in items)

    steps = []
    for op in case["ops"]:
        name, *args = op
        result = None
        if name == "now":
            NOW[0] = args[0]
        elif name == "set_text":
            carousel.set_text(screens[args[0]], *args[1:])
        elif name == "enable":
            carousel.enable(screens[args[0]], silent=args[1])
        elif name == "disable":
            carousel.disable(screens[args[0]])
        elif name == "set_priority":
            carousel.set_priority(screens[args[0]], args[1])
        elif name == "add_message":
            carousel.add_message(LCDLine(args[0], delay=args[1], resets_idle=args[2],
                                         chime_gcode=args[3]))
        elif name == "set_rewind":
            carousel.set_rewind()
        elif name == "get_next":
            result = line_json(carousel.get_next())
        elif name == "is_enabled":
            result = carousel.is_enabled(screens[args[0]])
        elif name == "get_set_to_show":
            result = ids(carousel.get_set_to_show())
        current = carousel.current_screen
        steps.append([result, {
            "enabled": ids(carousel.enabled_screens),
            "active_set": ids(carousel.active_set),
            "active_screens": [index[id(s)] for s in carousel.active_screens],
            "current": None if current is None else index[id(current)],
            "to_rewind": carousel.to_rewind,
            "messages": [line_json(m) for m in carousel.messages],
            "screens": [[s.text, s.changed, s.priority, s.to_chime, s.scroll_delay,
                         s.first_line_extra, s.scroll_amount, s.last_line_extra]
                        for s in screens]}])
    return steps


print(json.dumps([run_case(case) for case in request["cases"]]))
