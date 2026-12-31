/* Linked into one native guest by `atto-coverage run-native`.
 * Writes the guest's counters to $ATTO_COVERAGE_RECEIPT when the guest exits
 * or dies on a fatal signal. A guest that is killed or calls _exit leaves no
 * receipt, so no run is recorded.
 * Receipt: "ATTOCOV1", signal, entry status, entry result, count, count counters (u64). */
#include <fcntl.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

extern int64_t atto_cov_counters_v1[ATTO_COVERAGE_SITES];
static int receipt = -1;
static int64_t entry_status;
static int64_t entry_result;

static int put(const void *data, size_t size) {
    const char *at = data;
    while (size) {
        ssize_t n = write(receipt, at, size);
        if (n <= 0) return 0;
        at += n;
        size -= (size_t)n;
    }
    return 1;
}

/* Only async-signal-safe calls: this also runs inside the signal handler. */
static void publish(uint64_t signal_number) {
    static const uint64_t count = ATTO_COVERAGE_SITES;
    uint64_t head[3] = {signal_number, (uint64_t)entry_status, (uint64_t)entry_result};
    int out = receipt;
    if (out < 0) return;
    if (put("ATTOCOV1", 8) && put(head, sizeof head) && put(&count, sizeof count))
        put(atto_cov_counters_v1, sizeof atto_cov_counters_v1);
    receipt = -1;
    close(out);
}

static void at_exit(void) { publish(0); }

static void on_signal(int number) {
    publish((uint64_t)number);
    signal(number, SIG_DFL);
    raise(number);
}

__attribute__((constructor)) static void start(void) {
    static char stack[65536];
    static const int fatal[] = {SIGILL, SIGTRAP, SIGABRT, SIGFPE, SIGSEGV, SIGBUS};
    const char *path = getenv("ATTO_COVERAGE_RECEIPT");
    stack_t alternate = {0};
    struct sigaction action = {0};
    if (!path || (receipt = open(path, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0600)) < 0) {
        fputs("atto-coverage: cannot create the receipt\n", stderr);
        _exit(125);
    }
    alternate.ss_sp = stack;
    alternate.ss_size = sizeof stack;
    sigaltstack(&alternate, NULL);
    action.sa_handler = on_signal;
    action.sa_flags = SA_ONSTACK;
    for (size_t i = 0; i < sizeof fatal / sizeof *fatal; ++i) sigaction(fatal[i], &action, NULL);
    atexit(at_exit);
}

/* Cranelift objects have no main: call their one entry point. */
#if defined ATTO_COVERAGE_SCALAR_ENTRY
extern int32_t oreslang_scalar_entry(int64_t, int64_t, int64_t, int64_t, int64_t *);
#define ENTRY oreslang_scalar_entry(0, 0, 0, 0, &entry_result)
#elif defined ATTO_COVERAGE_NOMINAL_ENTRY
extern int32_t oreslang_nominal_entry_v1(int64_t *);
#define ENTRY oreslang_nominal_entry_v1(&entry_result)
#endif
#ifdef ENTRY
int main(void) {
    entry_status = ENTRY;
    return entry_status != 0;
}
#endif
