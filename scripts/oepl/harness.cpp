// Runs OpenEPaperLink's own oepl-radio-v2.h and ESP32_AP-Flasher/src/v2transport.cpp (included here),
// serialap.cpp (scripts/oepl/serialap_tu.cpp) and legacytransport.cpp, fb76dc8, unchanged, on the host,
// driven by the same script as crates/oepl/examples/v2_check.rs. The radio is a fake: its answers are
// scheduled per write of the S3; the clock moves only in vTaskDelay. CC BY-NC-SA 4.0 as the code it runs.
//
// Script (one op per line, hex without spaces, "-" = empty):
//   crc HEX | enc HEX | dec HEX MAX | build TYPE SEQ FLAGS HEX | check HEX | layout | consts
//   reset                                    a linked v2 radio: transport v2, reader running, 2 Mbaud
//   boot                                     a fresh AP: nothing changed (the process is new)
//   rb BAUD                                  the radio sends what is scheduled from here on at BAUD;
//                                            the S3 reads a byte only at that baud (else it is lost)
//   reply K DELAY TYPE SEQ|w FLAGS HEX       after the K-th write of the S3, the radio sends a frame
//                                            DELAY ms later (seq w = the seq of that K-th write)
//   replyraw K DELAY HEX                     the same with raw bytes
//   feed DELAY TYPE SEQ FLAGS HEX | feedraw DELAY HEX   bytes from the radio, DELAY ms from now
//   idle N                                   N passes of vTaskDelay(1) (the reader task's loop)
//   request TYPE HEX | block VER OFFSET TOTAL HEX       v2 request / sendBlock
//   ping | info | scp CHANNEL POWER | avail MAC VER SIZE TYPE ARG NEXT ATTEMPTS | cancel MAC
//                                            v2 ping / requestInfo / setChannelPower / sendDataAvail / cancelPending
//   online                                   bringAPOnline(AP_STATE_ONLINE)
//   aptask UNTIL                             APTask until the clock reaches UNTIL
//   ap                                       apInfo and the link
#include <Arduino.h>
#include <cstddef>
#include <iostream>
#include <sstream>
#define private public
#include V2_CPP
#undef private
#include "radioselftest.h"
#include "wifimanager.h"
// addCRC and checkCRC, newproto.cpp:108-121 unchanged (SCP> puts the checksum on the wire)
#include ADDCRC_INC

bool harnessReaderRunning();
void harnessReaderOn();

// --- what the three files need from the rest of the AP -------------------------------------------
Config config = {0, 255, 0, 0};  // lock 0, led 255: tag_db.cpp:396, :389 without apconfig.json
std::vector<tagRecord*> tagDB;
WifiManager wm;
LogPort Serial;
RadioPort Serial1;
void processBlockRequest(struct espBlockRequest*) {}
void processPreload(struct espBlockRequest*) {}
void processBlockServed(const struct v2BlockServed*) {}
void processXferComplete(struct espXferComplete*, bool) {}
void processXferTimeout(struct espXferComplete*, bool) {}
void processDataReq(struct espAvailDataReq*, bool, IPAddress, CheckinVia) {}
void processTagReturnData(struct espTagReturnData*, uint8_t, bool) {}
bool sendAPSegmentedData(const uint8_t*, String, uint16_t, bool, bool) { return false; }
bool showAPSegmentedInfo(const uint8_t*, bool) { return false; }
void updateContent(const uint8_t*) {}
void setAPchannel() {}
void logLine(const String&) {}
void logLine(const char*) {}
void powerControl(bool, uint8_t*, uint8_t) {}
RadioPins radioPinsFromConfig() { return RadioPins{}; }
bool radioSelfTest(const RadioPins&) { return false; }
void pinMode(int, int) {}
void digitalWrite(int, int) {}
int digitalRead(int) { return HIGH; }  // checkRadio (serialap.cpp:563-565): a radio is there

static uint32_t clk = 1000, until = 0;
static int writes = 0;
static uint32_t portBaud = 0, radioBaud = 115200;
static int inReset = 0;  // vTaskDelays left in APTagReset (serialap.cpp:141-147)
struct Stop {};
struct Sched { int k; uint32_t delay; std::vector<uint8_t> bytes; bool waitSeq; int type, flags; uint32_t baud; };
static std::vector<Sched> replies;
struct Byte { uint32_t at; uint8_t b; uint32_t baud; };
static std::vector<Byte> line;  // FIFO, as a UART
static size_t lineAt = 0;

static std::string hex(const uint8_t* p, size_t n) {
    std::string s; char b[3];
    for (size_t i = 0; i < n; i++) { snprintf(b, 3, "%02x", p[i]); s += b; }
    return s.empty() ? "-" : s;
}
static std::vector<uint8_t> unhex(const std::string& h) {
    std::vector<uint8_t> v;
    if (h == "-") return v;
    for (size_t i = 0; i + 1 < h.size(); i += 2) v.push_back((uint8_t)std::stoi(h.substr(i, 2), nullptr, 16));
    return v;
}
static void schedule(uint32_t delay, const std::vector<uint8_t>& b, uint32_t baud) {
    for (uint8_t c : b) line.push_back({clk + delay, c, baud});
}
static std::vector<uint8_t> frame(int type, int seq, int flags, const std::vector<uint8_t>& p) {
    uint8_t wire[V2_MAX_FRAME_COBS + 1];
    size_t n = v2BuildFrame(type, seq, flags, p.data(), p.size(), wire);
    return std::vector<uint8_t>(wire, wire + n);
}

// --- the fake C6 radio (op "c6"), as ARM_Tag_FW/OpenEPaperLink_esp32_C6_AP/main at fb76dc8 ----------
// Mirrored line for line in crates/oepl/examples/v2_check.rs; what it sends is printed ("r ..."), so
// the two fakes cannot drift apart unseen. Its answers come `delay` ms after the S3's write; transfer
// time on the wire is not modelled. Values main.c takes from the hardware are the fake's own: MAC,
// cacheKb (blockcache.c:49, heap dependent), lastResetReason, uptime (= the clock).
struct C6 {
    bool on = false;
    uint32_t baud = 115200;      // main.c: 115200 until FRM1 (:374 uart_switch_speed(V2_BAUD))
    bool v2 = false;             // v2Active() (v2link.c:79)
    uint8_t ascii[4] = {};       // processAscii's cmdbuffer (main.c:357)
    uint32_t switchAt = 0;       // FRM1: ACK>, uart_wait_tx_done, delay(V2_SWITCH_DELAY_MS) (main.c:372-374)
    uint32_t lastFrameMs = 0;    // v2link.c:26
    int lastRxSeq = -1;          // v2link.c:29
    std::vector<uint8_t> lastReply, rx;
    uint16_t caps = V2_CAP_FRAMING | V2_CAP_BLOCK_CACHE | V2_CAP_TAG_RETURN_DATA | V2_CAP_ALLOW_LIST;  // radioCaps (main.c:312-318), no CC1101
    uint8_t channel = 25, power = 10;  // curChannel, curPower (main.c:133-134)
    bool sch = true;             // SCH>%03d (main.c:335-337, CONFIG_OEPL_SUBGIG_SUPPORT=y in sdkconfig.defaults:9)
    uint32_t delay = 1, deafFrom = 0, deafTo = 0;
    int dropHello = 0;           // HELLOs lost while the radio still changes its baud rate (v2transport.cpp:213)
    uint16_t crcErrors = 0, overflows = 0, retransmits = 0, cacheKb = 64;
} c6;
static const uint8_t c6Mac[8] = {0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88};

static void c6send(const std::vector<uint8_t>& b) {
    printf("r at=%u b=%u %s\n", clk + c6.delay, c6.baud, hex(b.data(), b.size()).c_str());
    schedule(c6.delay, b, c6.baud);
}
static void c6str(std::string& s, const char* f, unsigned v) {
    char b[16];
    snprintf(b, sizeof b, f, v);
    s += b;
}
// v2HandleRequest (main.c:514-583), the requests the S3 sends in these cases
static void c6request(uint8_t type, const uint8_t* p, size_t len, uint8_t& rtype, std::vector<uint8_t>& r) {
    auto nak = [&](uint8_t code) { rtype = V2_NAK; r = {code}; };
    switch (type) {
        case V2_HELLO:
            if (len < sizeof(struct v2Hello)) nak(V2_NAK_BAD_LENGTH);
            else if (((const struct v2Hello*)p)->protoMajor != V2_PROTO_MAJOR) nak(V2_NAK_INVALID_PARAM);
            else {  // fillHelloReply (main.c:416-430)
                struct v2HelloReply hr = {};
                hr.protoMajor = V2_PROTO_MAJOR; hr.protoMinor = V2_PROTO_MINOR; hr.fwVersion = 0x0025; hr.hwType = 0xC6;
                memcpy(hr.mac, c6Mac, 8); hr.caps = c6.caps; hr.maxPayload = V2_MAX_PAYLOAD; hr.cacheKb = c6.cacheKb; hr.pendingSlots = 250;
                rtype = V2_HELLO_REPLY; r.assign((uint8_t*)&hr, (uint8_t*)&hr + sizeof hr);
            }
            break;
        case V2_HEARTBEAT:
        case V2_GET_STATS: {  // fillStatus (main.c:392-414)
            struct v2Status st = {};
            st.uptimeMs = clk; st.channel = c6.channel; st.subghzChannel = V2_NO_SUBGHZ_CHANNEL; st.txPowerDbm = (int8_t)c6.power;
            st.lastResetReason = 1; st.serialCrcErrors = c6.crcErrors; st.serialOverflows = c6.overflows; st.retransmits = c6.retransmits;
            rtype = V2_STATUS; r.assign((uint8_t*)&st, (uint8_t*)&st + sizeof st);
            break;
        }
        case V2_SET_CONFIG: {  // setConfig (main.c:432-474), the 802.15.4 part
            static const uint8_t channelList[6] = {11, 15, 20, 25, 26, 27};  // main.c:40
            if (len < V2_SET_CONFIG_MIN_LEN) { nak(V2_NAK_BAD_LENGTH); break; }
            auto* sc = (const struct v2SetConfig*)p;
            if (sc->channel != V2_CFG_UNCHANGED_U8 && !memchr(channelList, sc->channel, 6)) { nak(V2_NAK_INVALID_PARAM); break; }
            if (sc->channel != V2_CFG_UNCHANGED_U8) c6.channel = sc->channel;
            if (sc->txPowerDbm != V2_CFG_UNCHANGED_POWER) c6.power = (uint8_t)sc->txPowerDbm;
            break;
        }
        case V2_SET_PENDING:  // main.c:536-538, setPending :476-497 (the fake has free slots)
            if (len < sizeof(struct v2SetPending)) nak(V2_NAK_BAD_LENGTH);
            else if (((const struct v2SetPending*)p)->ttlMin == 0) nak(V2_NAK_INVALID_PARAM);
            break;
        case V2_CANCEL_PENDING:  // main.c:540-542
            if (len < sizeof(struct v2CancelPending)) nak(V2_NAK_BAD_LENGTH);
            break;
        case V2_ALLOW_CLEAR:  // main.c:552-554
            break;
        case V2_ALLOW_ADD:
        case V2_ALLOW_REMOVE:  // main.c:555-569 (the fake has room)
            if (len == 0 || len % 8 || len / 8 > V2_ALLOW_MAX_MACS) nak(V2_NAK_BAD_LENGTH);
            break;
        default:
            nak(V2_NAK_UNKNOWN_TYPE);
    }
}
// handleFrame (v2link.c:98-126), the radio's side
static void c6frame(const uint8_t* raw, size_t n) {
    auto* h = (const struct v2Header*)raw;
    if (h->type == V2_HELLO && c6.dropHello) { c6.dropHello--; return; }
    c6.lastFrameMs = clk;
    if (h->flags & V2_FLAG_RESPONSE) return;
    if (h->type != V2_HELLO && (int)h->seq == c6.lastRxSeq) {
        if (!c6.lastReply.empty()) c6send(c6.lastReply);
        return;
    }
    uint8_t rtype = V2_ACK;
    std::vector<uint8_t> r;
    c6request(h->type, raw + 3, n - 5, rtype, r);
    c6.lastRxSeq = h->seq;
    c6.lastReply = frame(rtype, h->seq, V2_FLAG_RESPONSE, r);
    c6send(c6.lastReply);
}
static void c6rx(const uint8_t* p, size_t n) {
    if (c6.switchAt && clk >= c6.switchAt) {  // main.c:374-377: V2_BAUD, uartFlushInput, v2Start (v2link.c:60-71)
        c6.baud = V2_BAUD; c6.v2 = true; c6.lastFrameMs = c6.switchAt; c6.switchAt = 0;
        c6.rx.clear(); c6.lastRxSeq = -1; c6.lastReply.clear();
    }
    if (c6.v2 && clk - c6.lastFrameMs > 5000) {  // main.c:1028-1033, V2_LINK_LOST_MS (:128)
        c6.v2 = false; c6.baud = 115200;
    }
    if (clk >= c6.deafFrom && clk < c6.deafTo) return;
    if (portBaud != c6.baud) return;
    for (size_t i = 0; i < n; i++) {
        uint8_t c = p[i];
        if (c6.v2) {  // v2RxBytes (v2link.c:128-153)
            if (c) { c6.rx.push_back(c); continue; }
            uint8_t raw[V2_MAX_FRAME_RAW];
            int k = c6.rx.empty() ? -1 : v2CobsDecode(c6.rx.data(), c6.rx.size(), raw, sizeof raw);
            c6.rx.clear();
            if (k >= 5 && v2CheckFrame(raw, k)) c6frame(raw, k);
            continue;
        }
        // processAscii (main.c:356-382)
        memmove(c6.ascii, c6.ascii + 1, 3);
        c6.ascii[3] = c;
        if (!memcmp(c6.ascii, "NFO?", 4)) {
            std::string s = "ACK>";  // espNotifyAPInfo (main.c:327-343)
            c6str(s, "TYP>%02X", 0xC6);
            c6str(s, "VER>%04X", 0x0025);
            s += "MAC>";
            for (int m = 0; m < 8; m++) c6str(s, "%02X", c6Mac[m]);
            c6str(s, "ZCH>%02X", c6.channel);
            if (c6.sch) c6str(s, "SCH>%03d", 255);  // NO_SUBGHZ_CHANNEL (main.c:130): no CC1101
            c6str(s, "ZPW>%02X", c6.power);
            c6str(s, "PEN>%02X", 0);
            c6str(s, "NOP>%02X", 0);
            c6str(s, "CAP>%04X", c6.caps);
            c6send(std::vector<uint8_t>(s.begin(), s.end()));
        }
        if (!memcmp(c6.ascii, "RDY?", 4)) c6send({'A', 'C', 'K', '>'});
        if (!memcmp(c6.ascii, "FRM1", 4)) {
            memset(c6.ascii, 0, 4);
            c6send({'A', 'C', 'K', '>'});
            c6.switchAt = clk + c6.delay + V2_SWITCH_DELAY_MS;
            return;  // "the rest of the buffer then belongs to the old speed"
        }
    }
}

uint32_t millis() { return clk; }
void vTaskDelay(uint32_t t) {
    // APTagReset is not ported (ours has no reset line): its waits do not count here, see the audit
    if (inReset) { inReset--; return; }
    clk += t;
    if (until && clk >= until) throw Stop{};
    if (!harnessReaderRunning()) return;
    radioTransport->onIdle();  // rxSerialTask (serialap.cpp:290-293)
    while (Serial1.available()) radioTransport->onByte(Serial1.read());
}
void logBytes(const uint8_t* p, size_t n) {
    std::string e; char b[5];
    for (size_t i = 0; i < n; i++) {
        uint8_t c = p[i];
        if (c == '\r') e += "\\r";
        else if (c == '\n') e += "\\n";
        else if (c >= 0x20 && c < 0x7F && c != '\\') e += (char)c;
        else { snprintf(b, sizeof b, "\\x%02x", c); e += b; }
    }
    printf("log %s\n", e.c_str());
}
void LogPort::println(const char* s) {
    if (strcmp(s, "Resetting tag") == 0) {  // APTagReset (serialap.cpp:130): not ported, see the audit
        inReset = 4;
        return;
    }
    std::string t = std::string(s) + "\r\n";
    logBytes((const uint8_t*)t.data(), t.size());
}
void RadioPort::write(const uint8_t* p, size_t n) {
    writes++;
    printf("w %d t=%u b=%u %s\n", writes, clk, portBaud, hex(p, n).c_str());
    uint8_t raw[V2_MAX_FRAME_RAW];
    if (c6.on) { c6rx(p, n); return; }
    int seq = v2CobsDecode(p, n - 1, raw, sizeof raw) >= 3 ? raw[1] : 0;
    for (auto& r : replies) {
        if (r.k != writes) continue;
        schedule(r.delay, r.waitSeq ? frame(r.type, seq, r.flags, r.bytes) : r.bytes, r.baud);
    }
}
int RadioPort::available() {
    while (lineAt < line.size() && line[lineAt].at <= clk && line[lineAt].baud != portBaud) lineAt++;
    return lineAt < line.size() && line[lineAt].at <= clk;
}
uint8_t RadioPort::read() { return line[lineAt++].b; }
void RadioPort::flush() { printf("flush t=%u\n", clk); }
void RadioPort::updateBaudRate(uint32_t baud) {
    portBaud = baud;
    printf("baud %u t=%u\n", baud, clk);
}
void RadioPort::begin(uint32_t baud, int, int, int) {
    portBaud = baud;
    printf("begin %u t=%u\n", baud, clk);
}
void wsSendSysteminfo() { printf("state online=%d state=%u t=%u\n", apInfo.isOnline, apInfo.state, clk); }
void refreshAllPending() { printf("refreshAllPending t=%u\n", clk); }

void harnessEvent(uint8_t* data, uint8_t len, uint8_t type) {
    struct { uint8_t* data; uint8_t len; uint8_t type; } rr = {data, len, type}, *r = &rr;
    switch (r->type) {
        case RX_CMD_ADR: {
            auto* e = (espAvailDataReq*)data;
            printf("ev ADR src=%s adr=%s\n", hex(e->src, 8).c_str(), hex((uint8_t*)&e->adr, sizeof(e->adr)).c_str());
            break;
        }
        case RX_CMD_RQB: {
            auto* e = (espBlockRequest*)data;
            printf("ev RQB ver=%llu blockId=%u src=%s\n", (unsigned long long)e->ver, e->blockId, hex(e->src, 8).c_str());
            break;
        }
        case RX_CMD_PRELOAD: {
            auto* e = (espBlockRequest*)data;
            printf("ev PRELOAD src=%s ver=%llu\n", hex(e->src, 8).c_str(), (unsigned long long)e->ver);
            break;
        }
        case RX_CMD_XFC:
        case RX_CMD_XTO: {
            auto* e = (espXferComplete*)data;
            printf("ev %s src=%s\n", r->type == RX_CMD_XFC ? "XFC" : "XTO", hex(e->src, 8).c_str());
            break;
        }
        case RX_CMD_TRD: {
            auto* e = (espTagReturnData*)data;
            printf("ev TRD src=%s len=%u data=%s\n", hex(e->src, 8).c_str(), e->len, hex((uint8_t*)&e->returnData, e->len).c_str());
            break;
        }
        case RX_CMD_BLS: {
            auto* b = (v2BlockServed*)data;
            printf("ev BLS mac=%s dataVer=%llu blockId=%u partsRequested=%u framesSent=%u lateMs=%d\n", hex(b->mac, 8).c_str(),
                   (unsigned long long)b->dataVer, b->blockId, b->partsRequested, b->framesSent, b->lateMs);
            break;
        }
        case RX_CMD_RDY: puts("ev RDY"); break;
        case RX_CMD_RSET: puts("ev RSET"); break;
        default: printf("ev %u len=%u\n", r->type, r->len);
    }
}

// --- layout and constants, from the reference's own header ---------------------------------------
#define F(s, f) printf(" %s@%zu+%zu", #f, offsetof(struct s, f), sizeof(((struct s*)0)->f))
#define S(s) printf("%s %zu", #s, sizeof(struct s))
static void layout() {
    S(v2Header); F(v2Header, type); F(v2Header, seq); F(v2Header, flags); puts("");
    S(v2Hello); F(v2Hello, protoMajor); F(v2Hello, protoMinor); F(v2Hello, wantedCaps); puts("");
    S(v2SetConfig); F(v2SetConfig, channel); F(v2SetConfig, subghzChannel); F(v2SetConfig, txPowerDbm); F(v2SetConfig, flags); F(v2SetConfig, ledBrightness); F(v2SetConfig, subghzSpeed); puts("");
    S(v2SetPending); F(v2SetPending, mac); F(v2SetPending, dataVer); F(v2SetPending, dataSize); F(v2SetPending, dataType); F(v2SetPending, dataTypeArg); F(v2SetPending, nextCheckin); F(v2SetPending, ttlMin); F(v2SetPending, flags); puts("");
    S(v2CancelPending); F(v2CancelPending, mac); puts("");
    S(v2DataChunk); F(v2DataChunk, dataVer); F(v2DataChunk, offset); F(v2DataChunk, totalSize); puts("");
    S(v2DataDrop); F(v2DataDrop, dataVer); puts("");
    S(v2HelloReply); F(v2HelloReply, protoMajor); F(v2HelloReply, protoMinor); F(v2HelloReply, fwVersion); F(v2HelloReply, hwType); F(v2HelloReply, mac); F(v2HelloReply, caps); F(v2HelloReply, maxPayload); F(v2HelloReply, cacheKb); F(v2HelloReply, pendingSlots); puts("");
    S(v2Status); F(v2Status, uptimeMs); F(v2Status, channel); F(v2Status, subghzChannel); F(v2Status, txPowerDbm); F(v2Status, lastResetReason); F(v2Status, pending); F(v2Status, pendingIdle); F(v2Status, cacheUsedKb); F(v2Status, rxFrames); F(v2Status, txFrames); F(v2Status, lateRequestsSkipped); F(v2Status, serialCrcErrors); F(v2Status, serialOverflows); F(v2Status, retransmits); F(v2Status, eventsQueued); puts("");
    S(v2Checkin); F(v2Checkin, mac); F(v2Checkin, timestampUs); F(v2Checkin, rssi); F(v2Checkin, lqi); F(v2Checkin, radio); F(v2Checkin, channel); F(v2Checkin, pan); F(v2Checkin, kind); F(v2Checkin, answeredVer); F(v2Checkin, answeredType); F(v2Checkin, adr); puts("");
    S(v2DataNeeded); F(v2DataNeeded, mac); F(v2DataNeeded, dataVer); F(v2DataNeeded, offset); F(v2DataNeeded, length); F(v2DataNeeded, pleaseWaitMs); puts("");
    S(v2BlockServed); F(v2BlockServed, mac); F(v2BlockServed, dataVer); F(v2BlockServed, blockId); F(v2BlockServed, partsRequested); F(v2BlockServed, framesSent); F(v2BlockServed, lateMs); puts("");
    S(v2XferEnd); F(v2XferEnd, mac); F(v2XferEnd, dataVer); puts("");
    S(v2TagReturnData); F(v2TagReturnData, mac); F(v2TagReturnData, timestampUs); F(v2TagReturnData, rssi); F(v2TagReturnData, lqi); puts("");
    S(v2Log); F(v2Log, level); puts("");
    S(v2Nak); F(v2Nak, code); puts("");
}
#define C(n) printf("%s=%lld\n", #n, (long long)(n))
static void consts() {
    C(V2_PROTO_MAJOR); C(V2_PROTO_MINOR); C(V2_BAUD); C(V2_MAX_PAYLOAD); C(V2_MAX_FRAME_RAW); C(V2_MAX_FRAME_COBS);
    C(V2_CHUNK_MAX); C(V2_BLOCK_SIZE); C(V2_ACK_TIMEOUT_MS); C(V2_RETRIES); C(V2_CHUNK_WINDOW); C(V2_HEARTBEAT_MS);
    C(V2_SWITCH_DELAY_MS); C(V2_FLAG_RESPONSE); C(V2_FLAG_RETRANSMIT);
    C(V2_HELLO); C(V2_HEARTBEAT); C(V2_SET_CONFIG); C(V2_SET_PENDING); C(V2_CANCEL_PENDING); C(V2_DATA_CHUNK);
    C(V2_DATA_DROP); C(V2_GET_STATS); C(V2_ALLOW_CLEAR); C(V2_ALLOW_ADD); C(V2_ALLOW_REMOVE); C(V2_CHECKIN);
    C(V2_DATA_NEEDED); C(V2_BLOCK_SERVED); C(V2_XFER_COMPLETE); C(V2_XFER_TIMEOUT); C(V2_TAG_RETURN_DATA); C(V2_LOG);
    C(V2_ACK); C(V2_NAK); C(V2_HELLO_REPLY); C(V2_STATUS);
    C(V2_NAK_UNKNOWN_TYPE); C(V2_NAK_BAD_LENGTH); C(V2_NAK_INVALID_PARAM); C(V2_NAK_NO_SLOT); C(V2_NAK_NO_CACHE_SPACE); C(V2_NAK_BUSY);
    C(V2_CAP_FRAMING); C(V2_CAP_BLOCK_CACHE); C(V2_CAP_SUBGHZ); C(V2_CAP_TAG_RETURN_DATA); C(V2_CAP_RESERVED_BAUD);
    C(V2_CAP_LOG); C(V2_CAP_ALLOW_LIST); C(V2_RADIO_24GHZ); C(V2_RADIO_SUBGHZ);
    C(V2_CFG_UNCHANGED_U8); C(V2_CFG_UNCHANGED_POWER); C(V2_CFG_LOG_FRAMES); C(V2_CFG_LOCK_MASK); C(V2_CFG_LOCK_SHIFT);
    C(V2_LOCK_OFF); C(V2_LOCK_LOCKED); C(V2_LOCK_LEARNING); C(V2_SUBGHZ_SPEED_250K); C(V2_SUBGHZ_SPEED_38K);
    C(V2_SET_CONFIG_MIN_LEN); C(V2_PENDING_DATA_FOLLOWS); C(V2_ALLOW_MAX_MACS); C(V2_NO_SUBGHZ_CHANNEL);
    C(V2_CHECKIN_FULL); C(V2_CHECKIN_SHORT);
}

static void showAp() {
    printf("ap online=%d state=%u type=%02x version=%04x channel=%u mac=%s power=%u pending=%u nop=%u caps=%04x link=%s activity=%u tx=%u rx=%u\n",
           apInfo.isOnline, apInfo.state, apInfo.type, apInfo.version, apInfo.channel, hex(apInfo.mac, 8).c_str(), apInfo.power,
           apInfo.pendingBuffer, apInfo.nop, apInfo.caps, radioTransport->name(), lastAPActivity, radioTxFrames, radioRxFrames);
}

int main() {
    std::string l;
    v2Transport.writeMutex = xSemaphoreCreateMutex();
    txActive = xSemaphoreCreateBinary();
    while (std::getline(std::cin, l)) {
        std::istringstream in(l);
        std::string op, h;
        in >> op;
        if (op == "crc") {
            in >> h; auto v = unhex(h);
            printf("%04x\n", v2Crc16(v.data(), v.size()));
        } else if (op == "enc") {
            in >> h; auto v = unhex(h);
            std::vector<uint8_t> d(v.size() + v.size() / 254 + 1);
            size_t n = v2CobsEncode(v.data(), v.size(), d.data());
            printf("%s\n", hex(d.data(), n).c_str());
        } else if (op == "dec") {
            size_t max; in >> h >> max; auto v = unhex(h);
            std::vector<uint8_t> d(max + 1);
            int n = v2CobsDecode(v.data(), v.size(), d.data(), max);
            if (n < 0) puts("-1"); else printf("%d %s\n", n, hex(d.data(), n).c_str());
        } else if (op == "build") {
            int t, s, f; in >> t >> s >> f >> h; auto v = unhex(h);
            uint8_t wire[V2_MAX_FRAME_COBS + 1 + 64];
            size_t n = v2BuildFrame(t, s, f, v.data(), v.size(), wire);
            printf("%zu %s\n", n, hex(wire, n).c_str());
        } else if (op == "check") {
            in >> h; auto v = unhex(h);
            printf("%d\n", v2CheckFrame(v.data(), (int)v.size()) ? 1 : 0);
        } else if (op == "layout") {
            layout();
        } else if (op == "consts") {
            consts();
        } else if (op == "reset") {
            clk = 1000; writes = 0; replies.clear(); line.clear(); lineAt = 0;
            v2Transport.rxLen = 0; v2Transport.rxDiscard = false; v2Transport.lastByteMs = 0;
            v2Transport.lastEventSeq = -1; v2Transport.txSeq = 0; v2Transport.dataNeededMs = 0;
            for (auto& s : v2Transport.out) s = v2Outstanding{};
            lastAPActivity = 0;
            radioTransport = v2RadioTransport();
            harnessReaderOn();
            portBaud = radioBaud = V2_BAUD;
            puts("reset");
        } else if (op == "boot") {
            puts("boot");
        } else if (op == "rb") {
            in >> radioBaud;
        } else if (op == "c6") {
            c6.on = true;
        } else if (op == "c6set") {
            std::string k; uint32_t a = 0, b = 0; in >> k >> a >> b;
            if (k == "caps") c6.caps = a;
            else if (k == "delay") c6.delay = a;
            else if (k == "deaf") { c6.deafFrom = a; c6.deafTo = b; }
            else if (k == "drophello") c6.dropHello = a;
            else if (k == "crc") { c6.crcErrors = a; c6.overflows = b; }
            else if (k == "sch") c6.sch = a;
            else if (k == "v2") { c6.v2 = true; c6.baud = V2_BAUD; c6.lastFrameMs = clk; }  // linked to an S3 that restarted
        } else if (op == "reply" || op == "replyraw") {
            int k; uint32_t d; in >> k >> d;
            Sched r{k, d, {}, false, 0, 0, radioBaud};
            if (op == "replyraw") { in >> h; r.bytes = unhex(h); }
            else {
                std::string s; in >> r.type >> s >> r.flags >> h; auto p = unhex(h);
                if (s == "w") { r.waitSeq = true; r.bytes = p; }
                else r.bytes = frame(r.type, std::stoi(s), r.flags, p);
            }
            replies.push_back(r);
        } else if (op == "feed") {
            uint32_t d; int t, s, f; in >> d >> t >> s >> f >> h;
            schedule(d, frame(t, s, f, unhex(h)), radioBaud);
        } else if (op == "feedraw") {
            uint32_t d; in >> d >> h;
            schedule(d, unhex(h), radioBaud);
        } else if (op == "idle") {
            int n; in >> n;
            for (int i = 0; i < n; i++) vTaskDelay(1);
        } else if (op == "request") {
            int t; in >> t >> h; auto p = unhex(h);
            uint8_t respType = 0, resp[48], respLen = 0;
            bool ok = v2Transport.request(t, p.data(), p.size(), &respType, resp, &respLen);
            printf("ret %d %u %s t=%u\n", ok, respType, hex(resp, respLen).c_str(), clk);
        } else if (op == "block") {
            unsigned long long ver; uint32_t off, tot; in >> ver >> off >> tot >> h; auto p = unhex(h);
            uint16_t c = v2Transport.sendBlock(p.data(), p.size(), ver, off, tot);
            printf("ret %u t=%u\n", c, clk);
        } else if (op == "ping") {
            printf("ret %d t=%u\n", v2Transport.ping(), clk);
        } else if (op == "info") {
            printf("ret %d t=%u\n", v2Transport.requestInfo(), clk);
        } else if (op == "scp") {
            int c, p; in >> c >> p;
            struct espSetChannelPower scp = {0, (uint8_t)c, (uint8_t)p};
            printf("ret %d t=%u\n", v2Transport.setChannelPower(&scp), clk);
        } else if (op == "avail" || op == "cancel") {
            struct pendingData pd = {};
            in >> h; auto mac = unhex(h); memcpy(pd.targetMac, mac.data(), 8);
            bool ok;
            if (op == "avail") {
                unsigned long long ver; unsigned size, type, arg, next, att;
                in >> ver >> size >> type >> arg >> next >> att;
                pd.availdatainfo.dataVer = ver; pd.availdatainfo.dataSize = size; pd.availdatainfo.dataType = type;
                pd.availdatainfo.dataTypeArgument = arg; pd.availdatainfo.nextCheckIn = next; pd.attemptsLeft = att;
                ok = v2Transport.sendDataAvail(&pd);
            } else {
                ok = v2Transport.cancelPending(&pd);
            }
            printf("ret %d t=%u\n", ok, clk);
        } else if (op == "online") {
            bool ok = bringAPOnline();
            printf("ret %d t=%u\n", ok, clk);
        } else if (op == "aptask") {
            in >> until;
            try { APTask(nullptr); } catch (Stop&) {}
            until = 0;
            printf("stopped t=%u\n", clk);
        } else if (op == "ap") {
            showAp();
        }
        fflush(stdout);
    }
}
