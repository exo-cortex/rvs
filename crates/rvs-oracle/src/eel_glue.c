/*
 * Thin C API over vis_avs' WDL-EEL2 for the rvs EEL oracle (dev only).
 *
 * Mirrors vis_avs/avs/vis_avs/avs_eelif.cpp: the same four AVS functions
 * (getosc, getspec, gettime, getkbmouse in its non-Winamp variant) and the
 * same per-preset global RAM handling. Audio and time are settable so both
 * interpreters see identical inputs; keyboard/mouse always read 0.
 */

#include "ns-eel.h"
#include "ns-eel-addfuncs.h"

#include <string.h>

#define AUDIO_BUFFER_LEN 576

/* [spectrum|waveform][left|right][576], as avs_eelif.cpp's eel_state.visdata */
static unsigned char visdata[2][2][AUDIO_BUFFER_LEN];
static double time_ms;

/* avs_eelif.cpp:62 */
static double getvis(unsigned char *vd, int bc, int bw, int ch, int xorv) {
    int x;
    int accum = 0;
    if (ch && ch != 1 && ch != 2) return 0.0;
    if (bw < 1) bw = 1;
    bc -= bw / 2;
    if (bc < 0) {
        bw += bc;
        bc = 0;
    }
    if (bc > (AUDIO_BUFFER_LEN - 1)) bc = AUDIO_BUFFER_LEN - 1;
    if (bc + bw > AUDIO_BUFFER_LEN) bw = AUDIO_BUFFER_LEN - bc;
    if (ch == 0) {
        for (x = 0; x < bw; x++) {
            accum += (vd[bc] ^ xorv) - xorv;
            accum += (vd[bc + AUDIO_BUFFER_LEN] ^ xorv) - xorv;
            bc++;
        }
        return (double)accum / ((double)bw * 255.0);
    }
    if (ch == 2) vd += AUDIO_BUFFER_LEN;
    for (x = 0; x < bw; x++) accum += (vd[bc++] ^ xorv) - xorv;
    return (double)accum / ((double)bw * 127.5);
}

static double getspec(void *self, double *band, double *bandw, double *chan) {
    (void)self;
    return getvis((unsigned char *)visdata, (int)(*band * AUDIO_BUFFER_LEN),
                  (int)(*bandw * AUDIO_BUFFER_LEN), (int)(*chan + 0.5), 0) * 0.5;
}

static double getosc(void *self, double *band, double *bandw, double *chan) {
    (void)self;
    return getvis((unsigned char *)&visdata[1], (int)(*band * AUDIO_BUFFER_LEN),
                  (int)(*bandw * AUDIO_BUFFER_LEN), (int)(*chan + 0.5), 128);
}

static double gettime(void *self, double *sc) {
    (void)self;
    return time_ms / 1000.0 - *sc;
}

static double getmouse(void *self, double *which) {
    (void)self;
    (void)which;
    return 0.0;
}

void NSEEL_HOSTSTUB_EnterMutex(void) {}
void NSEEL_HOSTSTUB_LeaveMutex(void) {}

void oracle_init(void) {
    NSEEL_init();
    NSEEL_addfunc_retval("getosc", 3, NSEEL_PProc_THIS, (void *)getosc);
    NSEEL_addfunc_retval("getspec", 3, NSEEL_PProc_THIS, (void *)getspec);
    NSEEL_addfunc_retval("gettime", 1, NSEEL_PProc_THIS, (void *)gettime);
    NSEEL_addfunc_retval("getkbmouse", 1, NSEEL_PProc_THIS, (void *)getmouse);
}

void oracle_set_audio(const unsigned char *data, double now_ms) {
    memcpy(visdata, data, sizeof(visdata));
    time_ms = now_ms;
}

void *oracle_vm_new(void) { return NSEEL_VM_alloc(); }

void oracle_vm_free(void *vm) { NSEEL_VM_free(vm); }

/* AVS_EEL_IF_Compile: global RAM and hooks are set before every compile. */
void *oracle_compile(void *vm, void **gram, const char *code) {
    NSEEL_VM_SetGRAM(vm, gram);
    NSEEL_VM_SetCustomFuncThis(vm, NULL);
    return NSEEL_code_compile(vm, code, 0);
}

void oracle_code_free(void *code) { NSEEL_code_free(code); }

void oracle_execute(void *code) {
    if (code) NSEEL_code_execute(code);
}

double *oracle_var(void *vm, const char *name) { return NSEEL_VM_regvar(vm, name); }

double *oracle_regs(void) { return NSEEL_getglobalregs(); }

void oracle_gram_free(void **gram) { NSEEL_VM_FreeGRAM(gram); }
