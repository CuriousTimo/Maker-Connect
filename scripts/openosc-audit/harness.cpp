// OpenOSC audit harness (docs/audits/openosc.md): the firmware's own SCPI engine (src/scpi/*, unchanged
// but for the .scpi_measure section attribute Mach-O refuses) behind a Backend with fixed values and no
// hardware. stdin: one SCPI message per line; stdout: one JSON line {"send":..,"reply":..} per message.
#include "openosc/board/current.hpp"
#include "openosc/scpi/engine.hpp"
#include <cstdio>
#include <string>

using namespace openosc;
namespace {
struct Fake final : scpi::Backend {
    ScopeRequest request{};
    dmm::Result result{};
    MeasurementMode mode = MeasurementMode::Oscilloscope;
    bool multimeter() const override { return mode == MeasurementMode::Multimeter; }
    const ScopeRequest &scopeRequest() const override { return request; }
    const scope::FrameMetadata *configuration() const override { return nullptr; }
    bool configureScope(const ScopeRequest &r) override { request = r; return true; }
    bool run(bool) override { return true; }
    void stop() override {}
    bool held() const override { return false; }
    bool waiting() const override { return false; }
    const scope::FrameView *frame(bool) override { return nullptr; }
    void releaseFrame() override {}
    const dmm::Result &meter() const override { return result; }
    DataStatus meterStatus() const override { return DataStatus::NoData; }
    bool selectFunction(dmm::Function) override { return false; }
    bool setAuto(bool) override { return false; }
    bool setRange(unsigned) override { return false; }
    bool holdMeter(bool) override { return false; }
    bool relativeMeter(bool) override { return false; }
    dmm::StatisticsView meterStatistics() const override { return {}; }
    void resetMeterStatistics() override {}
    MeasurementMode screen() const override { return mode; }
    bool screen(MeasurementMode m) override { mode = m; return true; }
    bool busy() const override { return false; }
    DataStatus operationStatus() const override { return DataStatus::Ok; }
    generator::Snapshot generator() const override { return {}; }
    bool configureGenerator(const generator::Settings &) override { return false; }
    bool output(bool) override { return false; }
    bool generatorStartup() const override { return false; }
    bool generatorStartup(bool) override { return false; }
    bool remote() const override { return true; }
    bool remote(bool) override { return true; }
    scpi::InstrumentFeatures instrumentFeatures() const override { return {board::Current::Name, board::Current::Features}; }
    const char *serial() const override { return "SERIAL"; }
    const char *version() const override { return "VERSION"; }
};
void json(const std::string &s) {
    std::putchar('"');
    for (unsigned char c : s) {
        if (c == '"' || c == '\\') std::printf("\\%c", c);
        else if (c < 0x20) std::printf("\\u%04x", c);
        else std::putchar(c);
    }
    std::putchar('"');
}
} // namespace

int main() {
    Fake backend;
    scpi::Engine engine(backend, scpi::Engine::Transport::Usb);
    char line[512];
    uint32_t now = 1;
    while (std::fgets(line, sizeof line, stdin)) {
        std::string send(line);
        for (unsigned char c : send) while (!engine.feed(c, now)) engine.poll(++now);
        std::string reply;
        for (int i = 0; i < 50; ++i) {
            engine.poll(++now);
            uint8_t buf[256];
            for (size_t n; (n = engine.read(buf, sizeof buf));) reply.append(reinterpret_cast<char *>(buf), n);
        }
        if (!send.empty() && send.back() == '\n') send.pop_back();
        std::printf("{\"send\":"); json(send); std::printf(",\"reply\":"); json(reply); std::printf("}\n");
    }
}
