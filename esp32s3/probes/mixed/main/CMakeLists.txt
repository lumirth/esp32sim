idf_component_register(SRCS "main.c" PRIV_REQUIRES esp_driver_gpio esp_driver_i2c esp_driver_spi
    esp_driver_pcnt esp_driver_i2s esp_pm esp_timer spi_flash esp_partition)
target_add_binary_data(${COMPONENT_LIB} "${CMAKE_CURRENT_LIST_DIR}/../../../src/board/k150/bmi270.bin" BINARY)
if(WRONG_PIN)
    target_compile_definitions(${COMPONENT_LIB} PRIVATE WRONG_PIN=1)
endif()
