// ESP-IDF v5.5.1. Compare actual cycle counter deltas with the system timer.
// The host samples clock residency while both FreeRTOS idle tasks can run.
#include <stdio.h>
#include "esp_cpu.h"
#include "esp_pm.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

static void window(const char *name) {
    printf("window %s\n", name);
    vTaskDelay(pdMS_TO_TICKS(50));
}

void app_main(void) {
    esp_pm_config_t policy = {.max_freq_mhz = 160, .min_freq_mhz = 10};
    ESP_ERROR_CHECK(esp_pm_configure(&policy));
    esp_pm_lock_handle_t cpu, apb;
    ESP_ERROR_CHECK(esp_pm_lock_create(ESP_PM_CPU_FREQ_MAX, 0, "cpu", &cpu));
    ESP_ERROR_CHECK(esp_pm_lock_create(ESP_PM_APB_FREQ_MAX, 0, "apb", &apb));
    ESP_ERROR_CHECK(esp_pm_lock_acquire(apb));
    ESP_ERROR_CHECK(esp_pm_lock_acquire(cpu));
    int64_t start = esp_timer_get_time(), end;
    uint32_t first = esp_cpu_get_cycle_count();
    do { end = esp_timer_get_time(); } while (end - start < 2000);
    printf("cycles/us %lu\n", (unsigned long)((esp_cpu_get_cycle_count() - first) / (end - start)));
    window("both");
    ESP_ERROR_CHECK(esp_pm_lock_release(cpu));
    window("apb");
    ESP_ERROR_CHECK(esp_pm_lock_release(apb));
    window("idle");
    puts("locks done");
}
