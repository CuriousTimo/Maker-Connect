# Audit: network cameras over MSE (go2rtc)

Reference: go2rtc v1.10.0 (`e220416fd477324be6d4e85491b1b2903a8bf4ee`, AlexxIT/go2rtc, MIT), `reference/go2rtc`.
Ours: `crates/hub/src/cameras/iso.rs`, `cameras/mp4.rs`, `cameras.rs` (`serve_mse`), the player
`cameras/video-rtc.js` (go2rtc's `www/video-rtc.js`, unchanged: same SHA-256).
Checker: `scripts/go2rtc-mse-audit-check.py` (records frames of a real camera through retina with
`crates/hub/examples/mse_record.rs`, runs go2rtc's own `pkg/mp4.Muxer` and `ContentType` on the same frames with
`scripts/go2rtc-mse-check/main.go`, compares record by record).

| Item | Reference | Ours | Result |
|---|---|---|---|
| Content type (`mse` answer) | `pkg/mp4/mime.go` `ContentType`, `pkg/h264/h264.go` `GetProfileLevelID` | `mp4::content_type` | identical |
| Init segment (`ftyp`+`moov`) | `pkg/mp4/muxer.go` `GetInit`, `pkg/iso` | `Muxer::get_init`, `iso.rs` | identical |
| Fragments (`moof`+`mdat`), 200 frames | `pkg/mp4/muxer.go` `GetPayload` | `Muxer::get_payload` | identical (200/200) |
| Start-of-access-unit filter | `pkg/h264/rtp.go:86-114` (with `annexb.AVCCNALUSize`, `annexb/annexb.go:93-106`) | `mp4::start_of_access_unit` | unit tests per case (`cameras::mp4::tests`) |
| `EncodeConfig`/`DecodeConfig`, profile sanitising | `pkg/h264/mpeg4.go`, `h264.go` | `mp4.rs` | unit tests; the profile also by the content type above |
| A failed first open: the viewer's error, opened again by the next viewer | `internal/streams/producer.go:63-78` `Dial` (state stays `stateNone`), `add_consumer.go:51`, `formatError` "streams: "; `internal/api/ws/ws.go:136-137` | `cameras::watch`, `serve_mse` | test `a_failed_open_is_the_viewers_error_and_the_next_viewer_opens_again`; difference: after the error ours closes the socket, go2rtc keeps reading |
| A session only while someone watches | `stream.go:64-77` `RemoveConsumer` → `stopProducers` (`:97-119`) → `producer.go:252-277` `stop` (`workerID++` ends `reconnect`, `:187-190`) | `cameras::watch`, `Viewing` (drop), `leave` | tests `a_session_runs_only_while_someone_watches`, `on_a_real_camera` (LSC .71 and .72, 2026-12-08); read, not run against go2rtc |

Result on the LSC Smart Connect indoor camera (`/Streaming/Channels/101`, H.264 Main 4.0, 1920x1080), with the
muxer files of v1.10.0 as they are: 202/202 identical (content type, init segment, 200 fragments). The run itself was
on 2026-11-16 at `7c05066`; `git diff 7c05066 e220416` is empty for `pkg/mp4/muxer.go`, `pkg/iso` and
`pkg/h264/mpeg4.go`, `mime.go` differs only in a comment, `h264.go` `NALUType`/`IsKeyframe` only on malformed input
(ported, unit tests). The harness builds against v1.10.0; a run at v1.10.0 needs the camera: not run.

Not covered:
- Ours, not go2rtc's: a new viewer first gets the frames since the last key frame (go2rtc's viewer waits for the
  next one); the fragments are still made by the ported muxer, one muxer per viewer as go2rtc's.
- The websocket exchange (`internal/mp4/ws.go`, `internal/api/ws/ws.go`): ported by reading; not run against go2rtc.
- The player: go2rtc's file unchanged, so not compared. v1.10.0's player (`VideoMSE` class) not seen playing:
  not checked in a browser. Its `{type: 'mse', value: codecs}` request
  (`video-rtc.js:453`) and the binary fragments it appends keep the same shape.
- The filter on real frames: the frames given to both muxers are already filtered (go2rtc's filter sits in its RTP
  depacketizer, which is retina's job here); the filter itself only by unit tests.
- Width and height: ours from retina, go2rtc's from its SPS decoder; equal for this camera (the init is identical),
  other cameras not yet.
- H.265, audio, go2rtc's other modes: not ported.
