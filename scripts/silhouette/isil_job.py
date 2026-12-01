"""Runs one mc-silhouette job through inkscape-silhouette's own Graphtec (d3c97e4), the way
sendto_silhouette.py effect() calls it (:1203-1320), and writes the bytes to argv[2].
Used only by scripts/silhouette-audit-check.py. GPL-2.0 reference code is imported, not copied.
argv: <reference tree> <cmdfile> <force_hardware or ''>; the job JSON on stdin."""
import io, json, sys
sys.path.insert(0, sys.argv[1])
from silhouette.Graphtec import SilhouetteCameo

job = json.load(sys.stdin)
cmd = open(sys.argv[2], "wb")
dev = SilhouetteCameo(log=io.StringIO(), cmdfile=cmd, inc_queries=True, dry_run=True,
                      progress_cb=lambda *a: None, force_hardware=sys.argv[3] or None)
dev.status()          # require_media_loaded :466
dev.get_version()     # :1221
s = job["setup"]
dev.setup(**s)
p = dict(job["plot"])
x_off, y_off = p.pop("x_off"), p.pop("y_off")
autocrop = p.pop("autocrop")
end_offset = p.pop("end_offset")
if autocrop:
    bbox = dev.plot(pathlist=p["pathlist"], mediawidth=p["mediawidth"], mediaheight=p["mediaheight"],
                    margintop=0, marginleft=0, bboxonly=None, endposition="start",
                    skip_init=p["skip_init"], skip_reset=p["skip_reset"])
    if len(bbox["bbox"].keys()):
        x_off -= bbox["bbox"]["llx"] * bbox["unit"]
        y_off -= bbox["bbox"]["ury"] * bbox["unit"]
dev.plot(pathlist=p["pathlist"], mediawidth=p["mediawidth"], mediaheight=p["mediaheight"],
         offset=(x_off, y_off), bboxonly=p["bboxonly"], endposition=p["endposition"],
         end_paper_offset=end_offset, skip_init=p["skip_init"], skip_reset=p["skip_reset"])
dev.status()          # :1293
cmd.close()
