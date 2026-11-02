/*
 * Frame log for the reference EmulationStation, the counterpart of
 * MiSTerStation's `perf-stats` feature (src/core/perf_stats.rs), loaded
 * with LD_PRELOAD by tools/profile/profile.py.
 *
 * It wraps SDL_GL_SwapWindow (one call per ES frame) and writes one line
 * per frame to $ES_PERF_LOG, in the same columns as MiSTerStation's log:
 * wall clock, thread and process CPU time, user-space instructions of the
 * rendering thread (perf_event_open, when allowed) and, unless built with
 * -DNO_MALLOC, the malloc/calloc/realloc/free calls and the heap in use
 * (mallinfo2). The NO_MALLOC variant is the one used under heaptrack and
 * valgrind, which replace the allocator themselves.
 *
 *   cc -O2 -shared -fPIC -o es-frame-shim.so es-frame-shim.c -ldl
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <linux/perf_event.h>
#include <malloc.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

static uint64_t clock_us(clockid_t c)
{
	struct timespec ts;
	clock_gettime(c, &ts);
	return (uint64_t)ts.tv_sec * 1000000u + (uint64_t)ts.tv_nsec / 1000u;
}

#ifndef NO_MALLOC
static uint64_t n_allocs, n_bytes, n_frees;

extern void *__libc_malloc(size_t);
extern void *__libc_calloc(size_t, size_t);
extern void *__libc_realloc(void *, size_t);
extern void __libc_free(void *);
extern void *__libc_memalign(size_t, size_t);

static inline void count_alloc(size_t n)
{
	__atomic_fetch_add(&n_allocs, 1, __ATOMIC_RELAXED);
	__atomic_fetch_add(&n_bytes, n, __ATOMIC_RELAXED);
}

void *malloc(size_t n)
{
	count_alloc(n);
	return __libc_malloc(n);
}

void *calloc(size_t a, size_t b)
{
	count_alloc(a * b);
	return __libc_calloc(a, b);
}

void *realloc(void *p, size_t n)
{
	count_alloc(n);
	if (p)
		__atomic_fetch_add(&n_frees, 1, __ATOMIC_RELAXED);
	return __libc_realloc(p, n);
}

void free(void *p)
{
	if (p)
		__atomic_fetch_add(&n_frees, 1, __ATOMIC_RELAXED);
	__libc_free(p);
}

void *memalign(size_t a, size_t n)
{
	count_alloc(n);
	return __libc_memalign(a, n);
}

int posix_memalign(void **out, size_t a, size_t n)
{
	void *p = memalign(a, n);
	if (!p)
		return 12; /* ENOMEM */
	*out = p;
	return 0;
}

void *aligned_alloc(size_t a, size_t n)
{
	return memalign(a, n);
}
#endif

static FILE *out;
static char buf[1 << 20];
static size_t len;
static uint64_t last_t, last_p, last_i, last_a, last_b, last_f, peak, frames;
static int perf_fd = -2;

static uint64_t read_instr(void)
{
	uint64_t v = 0;
	if (perf_fd >= 0 && read(perf_fd, &v, 8) != 8)
		v = 0;
	return v;
}

static void flush_buf(void)
{
	if (out && len) {
		fwrite(buf, 1, len, out);
		fflush(out);
	}
	len = 0;
}

static uint64_t start_us;

/* Every process of the run inherits LD_PRELOAD: only the one that swaps
 * GL buffers (ES) opens the log, at its first frame. */
__attribute__((constructor)) static void init(void)
{
	start_us = clock_us(CLOCK_REALTIME);
	last_p = clock_us(CLOCK_PROCESS_CPUTIME_ID);
}

__attribute__((destructor)) static void fini(void)
{
	flush_buf();
}

void SDL_GL_SwapWindow(void *window)
{
	static void (*real)(void *);
	if (!real)
		real = (void (*)(void *))dlsym(RTLD_NEXT, "SDL_GL_SwapWindow");
	real(window);
	if (perf_fd == -3)
		return;
	if (perf_fd == -2) {
		const char *path = getenv("ES_PERF_LOG");
		out = path && *path ? fopen(path, "w") : NULL;
		if (!out) {
			perf_fd = -3;
			return;
		}
		fprintf(out, "# es-frame-shim\n# start_us %llu\n", (unsigned long long)start_us);
		struct perf_event_attr attr;
		memset(&attr, 0, sizeof attr);
		attr.type = PERF_TYPE_HARDWARE;
		attr.size = sizeof attr;
		attr.config = PERF_COUNT_HW_INSTRUCTIONS;
		attr.exclude_kernel = 1;
		attr.exclude_hv = 1;
		perf_fd = (int)syscall(SYS_perf_event_open, &attr, 0, -1, -1, 0);
		fprintf(out, "# instructions %s\n# columns t_us thread_cpu_us proc_cpu_us instr "
			     "allocs alloc_bytes frees live_bytes peak_bytes cmds verts "
			     "cleared_px drawn_px presented_px tex_vram_bytes font_vram_bytes "
			     "tex_total_bytes texel_bytes frames\n",
			perf_fd >= 0 ? "yes" : "no");
		last_t = clock_us(CLOCK_THREAD_CPUTIME_ID);
		last_i = read_instr();
	}
	uint64_t t = clock_us(CLOCK_REALTIME);
	uint64_t ct = clock_us(CLOCK_THREAD_CPUTIME_ID);
	uint64_t cp = clock_us(CLOCK_PROCESS_CPUTIME_ID);
	uint64_t in = read_instr();
	uint64_t a = 0, b = 0, f = 0, live = 0;
#ifndef NO_MALLOC
	a = __atomic_load_n(&n_allocs, __ATOMIC_RELAXED);
	b = __atomic_load_n(&n_bytes, __ATOMIC_RELAXED);
	f = __atomic_load_n(&n_frees, __ATOMIC_RELAXED);
	struct mallinfo2 mi = mallinfo2();
	live = mi.uordblks + mi.hblkhd;
	if (live > peak)
		peak = live;
#endif
	if (len + 512 > sizeof buf)
		flush_buf();
	len += (size_t)snprintf(buf + len, sizeof buf - len,
				"%llu\t%llu\t%llu\t%llu\t%llu\t%llu\t%llu\t%llu\t%llu\t-\t-\t-\t-\t-\t-\t-\t-\t-\t1\n",
				(unsigned long long)t, (unsigned long long)(ct - last_t),
				(unsigned long long)(cp - last_p), (unsigned long long)(in - last_i),
				(unsigned long long)(a - last_a), (unsigned long long)(b - last_b),
				(unsigned long long)(f - last_f), (unsigned long long)live,
				(unsigned long long)peak);
	/* the first frames are written at once: the harness waits for the
	 * second one (the first comes from window creation) */
	if (++frames <= 2)
		flush_buf();
#ifndef NO_MALLOC
	last_a = __atomic_load_n(&n_allocs, __ATOMIC_RELAXED);
	last_b = __atomic_load_n(&n_bytes, __ATOMIC_RELAXED);
	last_f = __atomic_load_n(&n_frees, __ATOMIC_RELAXED);
#endif
	last_t = clock_us(CLOCK_THREAD_CPUTIME_ID);
	last_p = clock_us(CLOCK_PROCESS_CPUTIME_ID);
	last_i = read_instr();
}
