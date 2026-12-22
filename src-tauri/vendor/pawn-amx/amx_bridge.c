/*
 * Безопасный C bridge для CompuPhase AMX.
 * Оригинальные исходники и лицензия сохранены рядом с этим файлом.
 */
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include "amx.h"

/* Не допускаем сборки VM с несовместимым SA-MP cell ABI. */
typedef char samp_amx_requires_32_bit_cells[(sizeof(cell) == 4) ? 1 : -1];

#define SAMP_AMX_ERR_ARGUMENT (-1000)
#define SAMP_AMX_ERR_FORMAT   (-1001)
#define SAMP_AMX_ERR_LIMIT    (-1002)
#define SAMP_AMX_ERR_NAME     (-1003)
#define SAMP_AMX_ERR_USERDATA (-1004)
#define SAMP_AMX_MAX_MEMORY (64u * 1024u * 1024u)
#define SAMP_AMX_MAX_INSTRUCTION_BUDGET UINT64_C(100000000)
#define SAMP_AMX_USERDATA_TAG 0x53414D50L
#define SAMP_AMX_MAX_PUBLIC_NAME 255u

typedef struct samp_amx_instance {
    AMX amx;
    void *memory;
    uint64_t debug_break_count;
} samp_amx_instance;

/* AMX вызывает hook при исполнении OP_BREAK, добавленных компилятором с debug info. */
static int AMXAPI samp_amx_debug_hook(AMX *amx)
{
    samp_amx_instance *instance = NULL;

    if (amx == NULL) {
        return AMX_ERR_PARAMS;
    }
    if (amx_GetUserData(amx, SAMP_AMX_USERDATA_TAG, (void **)&instance) != AMX_ERR_NONE
        || instance == NULL) {
        return AMX_ERR_PARAMS;
    }

    if (instance->debug_break_count < UINT64_MAX) {
        instance->debug_break_count++;
    }
    return AMX_ERR_NONE;
}

extern const AMX_NATIVE_INFO core_Natives[];

int samp_amx_load(const uint8_t *data, size_t length, uint64_t instruction_budget, samp_amx_instance **output)
{
    AMX_HEADER header;
    samp_amx_instance *instance;
    int status;

    if (data == NULL || output == NULL || length < sizeof(AMX_HEADER)
        || instruction_budget == 0u || instruction_budget > SAMP_AMX_MAX_INSTRUCTION_BUDGET) {
        return SAMP_AMX_ERR_ARGUMENT;
    }
    *output = NULL;
    memcpy(&header, data, sizeof(header));
    amx_Align16(&header.magic);
    amx_Align32((uint32_t *)&header.size);
    amx_Align32((uint32_t *)&header.stp);

    if (header.magic != AMX_MAGIC || header.size < (int32_t)sizeof(AMX_HEADER)
        || (size_t)header.size > length || header.stp < header.size
        || header.hea < 0 || header.hea != header.size) {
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

    /*
     * Экземпляр только что создан и ещё не передан расширениям. Слоты userdata
     * принадлежат bridge: приводим их к известному состоянию перед регистрацией
     * debug hook, чтобы не зависеть от начального содержимого AMX структуры.
     */
#if AMX_USERNUM > 0
    {
        int slot;
        for (slot = 0; slot < AMX_USERNUM; slot++) {
            instance->amx.usertags[slot] = 0;
            instance->amx.userdata[slot] = NULL;
        }
    }
#else
    status = SAMP_AMX_ERR_USERDATA;
#endif

    if (status == AMX_ERR_NONE) {
        instance->amx.instruction_budget = instruction_budget;
        instance->amx.instruction_count = 0;
        status = amx_SetUserData(&instance->amx, SAMP_AMX_USERDATA_TAG, instance);
        if (status != AMX_ERR_NONE) {
            status = SAMP_AMX_ERR_USERDATA;
        }
    }
    if (status == AMX_ERR_NONE) {
        status = amx_SetDebugHook(&instance->amx, samp_amx_debug_hook);
    }
    if (status == AMX_ERR_NONE) {
        status = amx_Register(&instance->amx, core_Natives, -1);
    }
    if (status != AMX_ERR_NONE) {
        amx_Cleanup(&instance->amx);
        free(instance->memory);
        free(instance);
        return status;
    }

    *output = instance;
    return AMX_ERR_NONE;
}

/* Выполняет точку входа main() и возвращает фактический Pawn cell result. */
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

/* Выполняет экспортированную public-функцию по её имени. */
int samp_amx_exec_public(
    samp_amx_instance *instance,
    const char *name,
    size_t name_length,
    int32_t *result)
{
    char public_name[SAMP_AMX_MAX_PUBLIC_NAME + 1u];
    cell value = 0;
    int public_index = 0;
    int status;

    if (instance == NULL || name == NULL || result == NULL || name_length == 0u) {
        return SAMP_AMX_ERR_ARGUMENT;
    }
    if (name_length > SAMP_AMX_MAX_PUBLIC_NAME) {
        return SAMP_AMX_ERR_NAME;
    }
    if (memchr(name, '\0', name_length) != NULL) {
        return SAMP_AMX_ERR_NAME;
    }

    memcpy(public_name, name, name_length);
    public_name[name_length] = '\0';

    status = amx_FindPublic(&instance->amx, public_name, &public_index);
    if (status != AMX_ERR_NONE) {
        return status;
    }

    status = amx_Exec(&instance->amx, &value, public_index);
    if (status == AMX_ERR_NONE) {
        *result = (int32_t)value;
    }
    return status;
}

/* Возвращает число OP_BREAK, обработанных debug hook с момента загрузки VM. */
int samp_amx_debug_break_count(
    const samp_amx_instance *instance,
    uint64_t *result)
{
    if (instance == NULL || result == NULL) {
        return SAMP_AMX_ERR_ARGUMENT;
    }
    *result = instance->debug_break_count;
    return AMX_ERR_NONE;
}

void samp_amx_destroy(samp_amx_instance *instance)
{
    if (instance == NULL) {
        return;
    }
    // Сначала снимаем hook и user data вместе с внутренним состоянием AMX.
    if (instance->memory != NULL) {
        amx_SetDebugHook(&instance->amx, NULL);
        amx_SetUserData(&instance->amx, SAMP_AMX_USERDATA_TAG, NULL);
        amx_Cleanup(&instance->amx);
        free(instance->memory);
    }
    free(instance);
}
