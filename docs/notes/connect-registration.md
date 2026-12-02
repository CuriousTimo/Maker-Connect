Behaviour spec, clean room, from reference/prusa-connect @2e8c62b

=== (1) GET {url}/info ===
- Method + Path: No route at /info exists. The only "info" endpoint is GET /api/v1/auth/info.
- GET /info without sign-in: returns 404 Not Found, empty body.
- GET /api/v1/auth/info (no sign-in): returns 200 OK, Content-Type: application/json, body:
  {
    "provider": "<string, empty if no redirect sign-in>",
    "provider_name": "<string, omitted if no redirect sign-in>",
    "credentials": <bool, true if username/password accepted>,
    "redirect": <bool, true if login starts by redirecting browser>,
    "needs_setup": <bool, true while no account exists and setup path is open>
  }

=== (2) POST /p/register ===
- Method + Path: POST /p/register
- Sign-in needed: no (printer has no credentials yet)
- Request headers:
  - User-Agent: "Prusa-Connect-SDK-Printer/<version>" (e.g. "Prusa-Connect-SDK-Printer/0.9.0dev0")
  - User-Agent-Printer: printer type string (e.g. "1.3.1")
  - User-Agent-Version: firmware version string
  - Fingerprint: full 50-char fingerprint
  - Timestamp: unix timestamp
  - Clock-Adjusted: "1" if clock adjusted (optional)
- Request body (JSON):
  {
    "sn": "<serial>",
    "fingerprint": "<50-char fingerprint>",
    "printer_type": "<type string e.g. 1.3.1>",
    "firmware": "<firmware version>"
  }
- Status codes:
  - 200 OK → registration created, Code header returned
  - 400 Bad Request → payload unreadable or missing fingerprint
  - 503 Service Unavailable → registration table full (Retry-After: "54")
  - 500 Internal Server Error → registration could not be issued
- Response headers:
  - Code: 10-char registration code (alphabet ACDEFGHJKMNPQRSTUVWXYZ2345679)
- Response body: empty

=== (3) GET /add-printer/connect/{type}/{code} ===
- Method + Path: GET /add-printer/connect/{type}/{code}
- Sign-in needed: yes (web UI session)
- What the page asks the user:
  - Shows the printer model/icon derived from registration's printer_type
  - Displays the registration code (to compare with printer display)
  - Displays the fingerprint prefix (to compare with printer display)
  - Offers "Approve" and "Reject" buttons (when admission mode is "approval")
  - In "automatic" mode: shows "joining" state, no buttons
- What completing it does:
  - Approve → POST /api/v1/registrations/{code}/approve (operator decision)
  - Reject → DELETE /api/v1/registrations/{code} (forgets registration)
- Effect on (4):
  - After approval: next GET /p/register poll returns 200 with Token header
  - After rejection: next GET /p/register poll returns 404

=== (4) GET /p/register (poll) ===
- Method + Path: GET /p/register
- Sign-in needed: no (printer polls with Code header)
- Request headers:
  - Code: the 10-char code from POST /p/register response
  - Fingerprint: 16-char prefix of the 50-char fingerprint
  - Token: absent (not yet issued)
  - Timestamp, User-Agent, etc. as in (2)
- Status codes:
  - 202 Accepted → registration pending (no decision yet), printer keeps polling
  - 200 OK → approved, Token header returned (printer proceeds to WebSocket)
  - 404 Not Found → unknown/expired/rejected code (printer must re-register)
  - 500 Internal Server Error → completion failed
- Response headers (on 200):
  - Token: 20-char unpadded base32 token (printer presents on WebSocket)
- Response body: empty

=== File transfer to PrusaLink (SDK User-Agent) vs Buddy ===
No differentiation. Every printer receives files via the same two WebSocket commands:
- START_INLINE_DOWNLOAD (command name) with args: path (string, required), hash (string, required), team_id (integer, required), orig_size (bytes, integer, required)
- START_CONNECT_DOWNLOAD (command name) with identical args
Both commands are sent over the persistent WebSocket (/p/ws). The printer then fetches the file via HTTP (for START_CONNECT_DOWNLOAD) or the host streams bytes (for START_INLINE_DOWNLOAD). The printer_type from registration/INFO is used only for capability profile matching, not for selecting transfer method or arguments.
