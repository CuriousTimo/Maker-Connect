// OpenEPaperLink's own ESP32_AP-Flasher/src/serialap.cpp (fb76dc8), included unchanged, as its own
// translation unit (its headers have no include guards, so it cannot share one with v2transport.cpp).
// Below it: what the harness (scripts/oepl/harness.cpp) needs from inside this file. CC BY-NC-SA 4.0.
#include SERIALAP_CPP

// The reader task is not a task here: the harness's vTaskDelay runs its pass while this is set.
bool harnessReaderRunning() { return apReaderTask != nullptr; }
void harnessReaderOn() { apReaderTask = (TaskHandle_t)1; }

// addRXQueue's xQueueSend: the harness prints the message (rxCmd is this file's own struct)
void harnessEvent(uint8_t* data, uint8_t len, uint8_t type);
BaseType_t xQueueSend(QueueHandle_t, const void* item, uint32_t) {
    auto* r = *(rxCmd* const*)item;
    harnessEvent(r->data, r->len, r->type);
    if (r->data) free(r->data);
    delete r;
    return pdTRUE;
}
