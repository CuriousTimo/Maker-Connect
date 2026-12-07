// Host stand-in for the Arduino/FreeRTOS calls of OpenEPaperLink's v2transport.cpp, legacytransport.cpp
// and serialap.cpp, so the reference's own files compile unchanged on the host
// (scripts/oepl-audit-check.py). The clock, the radio's serial port, the log port, the queue to
// rxCmdProcessor and the pins are the harness's fakes (scripts/oepl/harness.cpp).
#pragma once
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <ctime>
#include <mutex>
#include <string>
#include <vector>

uint32_t millis();
void vTaskDelay(uint32_t ticks);  // the clock forward, then one pass of rxSerialTask
inline void delay(uint32_t ms) { vTaskDelay(ms); }
inline void delayMicroseconds(uint32_t) {}
#define portTICK_PERIOD_MS 1
#define portTICK_RATE_MS 1
#define portMAX_DELAY 0xFFFFFFFFu
#define pdTRUE 1
#define pdFALSE 0
#define pdPASS 1
#define PROGMEM
typedef int BaseType_t;
typedef void* SemaphoreHandle_t;
typedef void* QueueHandle_t;
typedef void* TaskHandle_t;
inline SemaphoreHandle_t xSemaphoreCreateMutex() { return (void*)1; }
inline SemaphoreHandle_t xSemaphoreCreateBinary() { return (void*)1; }
inline bool xSemaphoreTake(SemaphoreHandle_t, uint32_t) { return true; }
inline bool xSemaphoreGive(SemaphoreHandle_t) { return true; }
inline bool xPortInIsrContext() { return false; }
inline BaseType_t xSemaphoreTakeFromISR(SemaphoreHandle_t, void*) { return pdTRUE; }
inline BaseType_t xSemaphoreGiveFromISR(SemaphoreHandle_t, void*) { return pdTRUE; }
// Tasks are not started: the harness's vTaskDelay is the reader task (rxSerialTask).
inline BaseType_t xTaskCreate(void (*)(void*), const char*, uint32_t, void*, int, TaskHandle_t* h) {
    if (h) *h = (void*)1;
    return pdPASS;
}
inline void vTaskDelete(void*) {}
inline QueueHandle_t xQueueCreate(int, int) { return (void*)1; }
BaseType_t xQueueSend(QueueHandle_t, const void* item, uint32_t);  // harness: prints the message
inline BaseType_t xQueueReceive(QueueHandle_t, void*, uint32_t) { return pdFALSE; }

#define OUTPUT 1
#define INPUT_PULLDOWN 2
#define LOW 0
#define HIGH 1
void pinMode(int pin, int mode);
void digitalWrite(int pin, int v);
int digitalRead(int pin);
#define SERIAL_8N1 0

class String : public std::string {
   public:
    String(const char* s = "") : std::string(s) {}
    String(const std::string& s) : std::string(s) {}
    String(long v) : std::string(std::to_string(v)) {}
    String(unsigned long v) : std::string(std::to_string(v)) {}
    String(int v) : std::string(std::to_string(v)) {}
    String(unsigned v) : std::string(std::to_string(v)) {}
};
inline String operator+(const char* a, const String& b) { return String(std::string(a) + std::string(b)); }
inline String operator+(const String& a, const char* b) { return String(std::string(a) + b); }
inline String operator+(const String& a, const String& b) { return String(std::string(a) + std::string(b)); }
struct IPAddress {
    IPAddress(int, int, int, int) {}
    uint8_t operator[](int) const { return 0; }
};

void logBytes(const uint8_t* p, size_t n);
struct LogPort {
    void print(const char* s) { logBytes((const uint8_t*)s, strlen(s)); }
    void println(const char* s);  // harness: "Resetting tag" marks APTagReset
    void println(const String& s) { println(s.c_str()); }
    void write(const uint8_t* p, size_t n) { logBytes(p, n); }
    void write(char c) { logBytes((const uint8_t*)&c, 1); }
    void printf(const char* f, ...) __attribute__((format(printf, 2, 3))) {
        char b[512];
        va_list a;
        va_start(a, f);
        int n = vsnprintf(b, sizeof b, f, a);
        va_end(a);
        logBytes((const uint8_t*)b, (size_t)n);
    }
};
struct RadioPort {
    void write(const uint8_t* p, size_t n);
    void write(uint8_t c) { write(&c, 1); }
    void print(const char* s) { write((const uint8_t*)s, strlen(s)); }
    int available();
    uint8_t read();
    void flush();
    void updateBaudRate(uint32_t baud);
    void begin(uint32_t baud, int, int, int);
    void setRxBufferSize(size_t) {}
    void end() {}
};
extern LogPort Serial;
extern RadioPort Serial1;
