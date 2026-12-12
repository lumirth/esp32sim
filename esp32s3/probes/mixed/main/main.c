// ESP-IDF v5.5.1 diagnostic for a freshly erased simulated K150.
// PM1 v1.9, BMI270 DS000-08 sections 4.4-4.7, ST7789P3, K150 v0.6.
#include <stdio.h>
#include <string.h>
#include "driver/gpio.h"
#include "driver/i2c_master.h"
#include "driver/i2s_std.h"
#include "driver/pulse_cnt.h"
#include "driver/spi_master.h"
#include "esp_partition.h"
#include "esp_pm.h"
#include "soc/pcnt_reg.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

#define CHECK ESP_ERROR_CHECK
static i2c_master_dev_handle_t pm, imu;
static spi_device_handle_t lcd;
static TaskHandle_t owner;
static DMA_ATTR uint8_t pixels[4096];
static volatile unsigned interrupts;
static volatile uint16_t seen[128];

static i2c_master_dev_handle_t device(i2c_master_bus_handle_t bus, unsigned addr) {
    i2c_device_config_t cfg = {.device_address = addr, .scl_speed_hz = 400000};
    i2c_master_dev_handle_t dev;
    CHECK(i2c_master_bus_add_device(bus, &cfg, &dev));
    return dev;
}

static void reg(i2c_master_dev_handle_t dev, uint8_t r, uint8_t v) {
    uint8_t data[] = {r, v};
    CHECK(i2c_master_transmit(dev, data, sizeof(data), 50));
}

static void read_regs(uint8_t r, uint8_t *data, size_t n) {
    CHECK(i2c_master_transmit_receive(imu, &r, 1, data, n, 50));
}

static void power_up(void) {
    i2c_master_bus_handle_t bus;
    i2c_master_bus_config_t cfg = {.i2c_port = 0, .sda_io_num = 47, .scl_io_num = 48,
        .clk_source = I2C_CLK_SRC_DEFAULT, .glitch_ignore_cnt = 7, .flags.enable_internal_pullup = true};
    CHECK(i2c_new_master_bus(&cfg, &bus));
    pm = device(bus, 0x6e);
    imu = device(bus, 0x68);
    reg(pm, 0x13, 0x13);
    reg(pm, 0x10, 12);
    reg(pm, 0x11, 12);
    gpio_config_t pins = {.pin_bit_mask = (1ULL<<21) | (1ULL<<45), .mode = GPIO_MODE_OUTPUT};
    CHECK(gpio_config(&pins));
    vTaskDelay(2);
    CHECK(gpio_set_level(21, 1));
}

static bool initialize_imu(void) {
    extern const uint8_t image[] asm("_binary_bmi270_bin_start");
    reg(imu, 0x7c, 0);
    vTaskDelay(2);
    reg(imu, 0x59, 0);
    uint8_t chunk[129] = {0x5e};
    for (int i = 0; i < 8192; i += 128) {
        reg(imu, 0x5b, (i/2)&15);
        reg(imu, 0x5c, i/32);
        memcpy(chunk+1, image+i, 128);
        CHECK(i2c_master_transmit(imu, chunk, sizeof(chunk), 50));
    }
    reg(imu, 0x59, 1);
    vTaskDelay(25);
    uint8_t status;
    read_regs(0x21, &status, 1);
    return (status&15) == 1;
}

static void send(bool data, const void *src, unsigned bytes) {
    CHECK(gpio_set_level(45, data));
    spi_transaction_t t = {.length = bytes*8, .tx_buffer = src};
    CHECK(spi_device_polling_transmit(lcd, &t));
}

static void command(uint8_t cmd) { send(false, &cmd, 1); }

static void prepare_screen(void) {
    spi_bus_config_t bus = {.mosi_io_num = 39, .miso_io_num = -1, .sclk_io_num = 40,
        .quadwp_io_num = -1, .quadhd_io_num = -1, .max_transfer_sz = sizeof(pixels)};
    spi_device_interface_config_t dev = {.spics_io_num = 41, .clock_speed_hz = 10000000, .queue_size = 1};
    CHECK(spi_bus_initialize(SPI3_HOST, &bus, SPI_DMA_CH_AUTO));
    CHECK(spi_bus_add_device(SPI3_HOST, &dev, &lcd));
    command(0x11);
    vTaskDelay(8);
    command(0x3a);
    send(true, (uint8_t[]){0x55}, 1);
    command(0x29);
    command(0x2a);
    send(true, (uint8_t[]){0, 60, 0, 123}, 4);
    command(0x2b);
    send(true, (uint8_t[]){0, 50, 0, 81}, 4);
    // One stripe boundary per row, different bytes in each pixel.
    for (int i = 0; i < 2048; ++i) {
        pixels[2*i] = (i/64)&1 ? 0xf8 : 0x07;
        pixels[2*i+1] = (i/64)&1 ? 0 : 0xe0;
    }
}

static void audio(void) {
    i2s_chan_handle_t tx;
    i2s_chan_config_t cfg = I2S_CHANNEL_DEFAULT_CONFIG(I2S_NUM_0, I2S_ROLE_MASTER);
    CHECK(i2s_new_channel(&cfg, &tx, NULL));
    i2s_std_config_t std = {
        .clk_cfg = I2S_STD_CLK_DEFAULT_CONFIG(16000),
        .slot_cfg = I2S_STD_PHILIPS_SLOT_DEFAULT_CONFIG(I2S_DATA_BIT_WIDTH_16BIT, I2S_SLOT_MODE_STEREO),
        .gpio_cfg = {.mclk = 18, .bclk = 17, .ws = 15, .dout = 14, .din = -1},
    };
    CHECK(i2s_channel_init_std_mode(tx, &std));
    size_t n;
    CHECK(i2s_channel_preload_data(tx, pixels, sizeof(pixels), &n));
    assert(n == sizeof(pixels));
    CHECK(i2s_channel_enable(tx));
}

static void IRAM_ATTR rising(void *arg) {
    unsigned n = interrupts;
    if (n < 128) seen[n] = REG_READ(PCNT_U0_CNT_REG);
    interrupts = n + 1;
}

static pcnt_unit_handle_t counter(void) {
    pcnt_unit_handle_t unit;
    pcnt_unit_config_t u = {.low_limit = -1000, .high_limit = 1000};
    CHECK(pcnt_new_unit(&u, &unit));
    pcnt_chan_config_t cfg = {.edge_gpio_num = 5, .level_gpio_num = -1};
#ifdef WRONG_PIN
    cfg.edge_gpio_num = 6;
#endif
    pcnt_channel_handle_t ch;
    CHECK(pcnt_new_channel(unit, &cfg, &ch));
    CHECK(pcnt_channel_set_edge_action(ch, PCNT_CHANNEL_EDGE_ACTION_INCREASE, PCNT_CHANNEL_EDGE_ACTION_HOLD));
    CHECK(pcnt_unit_enable(unit));
    CHECK(pcnt_unit_clear_count(unit));
    CHECK(pcnt_unit_start(unit));
    CHECK(gpio_set_direction(5, GPIO_MODE_INPUT));
    CHECK(gpio_set_intr_type(5, GPIO_INTR_POSEDGE));
    CHECK(gpio_install_isr_service(0));
    CHECK(gpio_isr_handler_add(5, rising, NULL));
    return unit;
}

static void writer(void *arg) {
    const esp_partition_t *part = esp_partition_find_first(ESP_PARTITION_TYPE_DATA, 0x40, "scratch");
    assert(part && xPortGetCoreID() == 1);
    uint8_t src[256], dst[256];
    for (int i = 0; i < 256; ++i) src[i] = i^0xa5;
    ulTaskNotifyTake(pdTRUE, portMAX_DELAY);
    if (!gpio_get_level(7)) {
        CHECK(esp_partition_write(part, 0, src, sizeof(src)));
        CHECK(esp_partition_read(part, 0, dst, sizeof(dst)));
        assert(!memcmp(src, dst, sizeof(dst)));
    }
    xTaskNotifyGive(owner);
    vTaskDelete(NULL);
}

void app_main(void) {
    assert(xPortGetCoreID() == 0);
    puts("power");
    power_up();
    puts("upload");
    if (!initialize_imu()) { puts("sensor not ready"); return; }
    puts("panel");
    prepare_screen();
    esp_pm_config_t policy = {.max_freq_mhz = 160, .min_freq_mhz = 10};
    CHECK(esp_pm_configure(&policy));
    esp_pm_lock_handle_t cpu;
    CHECK(esp_pm_lock_create(ESP_PM_CPU_FREQ_MAX, 0, "load", &cpu));
    CHECK(esp_pm_lock_acquire(cpu));
    puts("audio");
    audio();
    pcnt_unit_handle_t unit = counter();
    // Strap G7 high for the no-program control, sampled only by the worker.
    gpio_config_t mode = {.pin_bit_mask = 1ULL<<7, .mode = GPIO_MODE_INPUT, .pull_down_en = true};
    CHECK(gpio_config(&mode));
    owner = xTaskGetCurrentTaskHandle();
    TaskHandle_t task;
    assert(xTaskCreatePinnedToCore(writer, "scratch", 3072, NULL, 5, &task, 1) == pdPASS);
    reg(imu, 0x49, 0x40);
    reg(imu, 0x7d, 4);
    puts("window begin");
    for (int i = 0; i < 8; ++i) {
        command(0x2c);
        if (i == 0) xTaskNotifyGive(task);
        send(true, pixels, sizeof(pixels));
        if (i == 2) CHECK(esp_pm_lock_release(cpu));
        if (i == 5) CHECK(esp_pm_lock_acquire(cpu));
        vTaskDelay(2);
    }
    assert(ulTaskNotifyTake(pdTRUE, 100) == 1);
    int count;
    CHECK(pcnt_unit_get_count(unit, &count));
    uint8_t len[2], samples[96];
    read_regs(0x24, len, 2);
    unsigned bytes = len[0] + 256*len[1];
    assert(bytes && bytes <= sizeof(samples) && bytes%6 == 0);
    read_regs(0x26, samples, bytes);
    for (int i = 0; i < bytes; i += 6) {
        assert(samples[i+5] == 0x10);
    }
    unsigned prev = 0;
    for (int i = 0; i < interrupts && i < 128; ++i) {
        unsigned next = seen[i];
        if (next != prev + 1) printf("gap %u %u\n", prev, next);
        prev = next;
    }
    printf("result pulses=%d irq=%u fifo=%u\n", count, interrupts, bytes);
    CHECK(esp_pm_lock_release(cpu));
}
