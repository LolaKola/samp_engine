/*
 * Безопасный C bridge для CompuPhase AMX.
 * Оригинальные исходники и лицензия сохранены рядом с этим файлом.
 */
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include "amx.h"

/* Не допускаем случайной сборки VM с несовместимым SA-MP cell ABI. */
typedef char samp_amx_requires_32_bit_cells[(sizeof(cell) == 4) ? 1 : -1];

#define SAMP_AMX_ERR_ARGUMENT (-1000)
#define SAMP_AMX_ERR_FORMAT   (-1001)
#define SAMP_AMX_ERR_LIMIT    (-1002)
#define SAMP_AMX_MAX_MEMORY (64u * 1024u * 1024u)

typedef struct samp_amx_instance {
    AMX amx;
    void *memory;
} samp_amx_instance;

extern const AMX_NATIVE_INFO core_Natives[];

int samp_amx_load(const uint8_t *data, size_t length, samp_amx_instance **output)
{
    AMX_HEADER header;
    samp_amx_instance *instance;
    int status;

    if (data == NULL || output == NULL || length < sizeof(AMX_HEADER)) {
        return SAMP_AMX_ERR_ARGUMENT;
    }
    *output = NULL;
    memcpy(&header, data, sizeof(header));
    amx_Align16(&header.magic);
    amx_Align32((uint32_t *)&header.size);
    amx_Align32((uint32_t *)&header.stp);

    if (header.magic != AMX_MAGIC || header.size < sizeof(AMX_HEADER)
        || (size_t)header.size > length || header.stp < header.size) {
        return SAMP_AMX_ERR_FORMAT;
    }
    if ((size_t)header.stp > SAMP_AMX_MAX_MEMORY) {
        return SAMP_AMX_ERR_LIMIT;
    }

    instance = (samp_amx_instance *)calloc(1, sizeof(*instance));
    if (instance == NULL) {
        return AMX_ERR_MEMORY;
    }
    instance->memory = calloc(1, (size_t)header.stp);
    if (instance->memory == NULL) {
        free(instance);
        return AMX_ERR_MEMORY;
    }
    memcpy(instance->memory, data, (size_t)header.size);

    status = amx_Init(&instance->amx, instance->memory);
    if (status != AMX_ERR_NONE) {
        free(instance->memory);
        free(instance);
        return status;
    }
    status = amx_Register(&instance->amx, core_Natives, -1);
    if (status != AMX_ERR_NONE) {
        amx_Cleanup(&instance->amx);
        free(instance->memory);
        free(instance);
        return status;
    }
    *output = instance;
    return AMX_ERR_NONE;
}

int samp_amx_exec_main(samp_amx_instance *instance, int32_t *result)
{
    cell value = 0;
    int status;
    if (instance == NULL || result == NULL) {
        return SAMP_AMX_ERR_ARGUMENT;
    }
    status = amx_Exec(&instance->amx, &value, AMX_EXEC_MAIN);
    if (status == AMX_ERR_NONE) {
        *result = (int32_t)value;
    }
    return status;
}

void samp_amx_destroy(samp_amx_instance *instance)
{
    if (instance == NULL) {
        return;
    }
    // Cleanup снимает внутреннее состояние VM до освобождения выделенной памяти.
    if (instance->memory != NULL) {
        amx_Cleanup(&instance->amx);
        free(instance->memory);
    }
    free(instance);
}
