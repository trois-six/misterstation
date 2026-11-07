/*
 * Screenshots and keys for programs running on SDL's offscreen video
 * driver (no window, no X server), loaded with LD_PRELOAD by
 * run-gpu-offscreen.sh. With SDL_VIDEODRIVER=offscreen, SDL renders
 * through EGL on the device SDL_HINT_EGL_DEVICE names (EGL_EXT_platform_
 * device: a real GPU, or Mesa's llvmpipe), into a pbuffer nobody shows;
 * this shim keeps a copy of the last frame presented and injects keys.
 *
 * Frames: every SDL_GL_SwapWindow reads the frame being swapped
 * (glReadPixels of the current framebuffer, before the swap), every
 * SDL_UpdateWindowSurface(Rects) the window surface (software rendering),
 * so the copy is always what the window would show.
 *
 * Commands, one per line, from the FIFO named by GPU_OFFSCREEN_FIFO:
 *   key NAME    SDL_KEYDOWN then SDL_KEYUP of the key SDL names NAME
 *               (SDL_GetKeyFromName: Return, Down, F5, Escape...)
 *   shot PATH   writes the last frame to PATH (binary PPM)
 * Each command's completion is appended to GPU_OFFSCREEN_LOG (if set) as
 * "done <command>", so the driving script can wait for it.
 * GPU_OFFSCREEN_INFO (if set) receives GL_VENDOR, GL_RENDERER and
 * GL_VERSION of the first GL frame.
 *
 *   cc -O1 -shared -fPIC $(pkg-config --cflags sdl2) \
 *      -o gpu-offscreen.so gpu-offscreen.c -ldl -lpthread
 */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <SDL.h>
#include <dlfcn.h>
#include <errno.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define GL_VENDOR 0x1F00
#define GL_RENDERER 0x1F01
#define GL_VERSION 0x1F02
#define GL_RGBA 0x1908
#define GL_UNSIGNED_BYTE 0x1401
#define GL_PACK_ALIGNMENT 0x0D05

typedef void (*read_pixels_fn)(int, int, int, int, unsigned, unsigned, void *);
typedef const unsigned char *(*get_string_fn)(unsigned);
typedef void (*pixel_store_fn)(unsigned, int);
typedef void *(*get_proc_fn)(const char *);

static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
/* the last frame, top-down RGBA rows */
static unsigned char *frame;
static int frame_w, frame_h;
static size_t frame_cap;
/* the GL read-back buffer (bottom-up rows) */
static unsigned char *readback;
static size_t readback_cap;

static void *sym(const char *name)
{
	void *p = dlsym(RTLD_DEFAULT, name);
	if(!p)
	{
		fprintf(stderr, "gpu-offscreen: %s not found\n", name);
		abort();
	}
	return p;
}

/* a GL function through eglGetProcAddress (SDL loads libEGL itself) */
static void *gl_proc(const char *name)
{
	static get_proc_fn egl_get_proc;
	if(!egl_get_proc)
	{
		void *egl = dlopen("libEGL.so.1", RTLD_NOW | RTLD_GLOBAL);
		if(!egl)
		{
			fprintf(stderr, "gpu-offscreen: libEGL.so.1: %s\n", dlerror());
			abort();
		}
		egl_get_proc = (get_proc_fn)dlsym(egl, "eglGetProcAddress");
	}
	void *p = egl_get_proc(name);
	if(!p)
	{
		fprintf(stderr, "gpu-offscreen: %s not found\n", name);
		abort();
	}
	return p;
}

static int grow(unsigned char **buf, size_t *cap, size_t size)
{
	if(size <= *cap)
		return 1;
	unsigned char *p = realloc(*buf, size);
	if(!p)
		return 0;
	*buf = p;
	*cap = size;
	return 1;
}

static void write_info(void)
{
	const char *path = getenv("GPU_OFFSCREEN_INFO");
	if(!path)
		return;
	get_string_fn get_string = (get_string_fn)gl_proc("glGetString");
	FILE *f = fopen(path, "w");
	if(!f)
		return;
	const unsigned char *vendor = get_string(GL_VENDOR);
	const unsigned char *renderer = get_string(GL_RENDERER);
	const unsigned char *version = get_string(GL_VERSION);
	fprintf(f, "%s | %s | %s\n", vendor ? (const char *)vendor : "?",
		renderer ? (const char *)renderer : "?", version ? (const char *)version : "?");
	fclose(f);
}

void SDL_GL_SwapWindow(SDL_Window *window)
{
	static void (*real)(SDL_Window *);
	static read_pixels_fn read_pixels;
	static pixel_store_fn pixel_store;
	static void (*drawable_size)(SDL_Window *, int *, int *);
	if(!real)
	{
		real = (void (*)(SDL_Window *))dlsym(RTLD_NEXT, "SDL_GL_SwapWindow");
		drawable_size = (void (*)(SDL_Window *, int *, int *))sym("SDL_GL_GetDrawableSize");
		read_pixels = (read_pixels_fn)gl_proc("glReadPixels");
		pixel_store = (pixel_store_fn)gl_proc("glPixelStorei");
		write_info();
	}
	int w = 0, h = 0;
	drawable_size(window, &w, &h);
	size_t row = (size_t)w * 4;
	if(w > 0 && h > 0 && grow(&readback, &readback_cap, row * (size_t)h))
	{
		pixel_store(GL_PACK_ALIGNMENT, 1);
		read_pixels(0, 0, w, h, GL_RGBA, GL_UNSIGNED_BYTE, readback);
		pthread_mutex_lock(&lock);
		if(grow(&frame, &frame_cap, row * (size_t)h))
		{
			for(int y = 0; y < h; y++)
				memcpy(frame + (size_t)y * row, readback + (size_t)(h - 1 - y) * row, row);
			frame_w = w;
			frame_h = h;
		}
		pthread_mutex_unlock(&lock);
	}
	real(window);
}

/* copies the window surface (software rendering) */
static void copy_surface(SDL_Window *window)
{
	static SDL_Surface *(*get_surface)(SDL_Window *);
	static int (*convert)(int, int, Uint32, const void *, int, Uint32, void *, int);
	if(!get_surface)
	{
		get_surface = (SDL_Surface * (*)(SDL_Window *)) sym("SDL_GetWindowSurface");
		convert = (int (*)(int, int, Uint32, const void *, int, Uint32, void *, int))sym("SDL_ConvertPixels");
	}
	SDL_Surface *s = get_surface(window);
	if(!s || !s->pixels)
		return;
	pthread_mutex_lock(&lock);
	if(grow(&frame, &frame_cap, (size_t)s->w * 4 * (size_t)s->h))
	{
		convert(s->w, s->h, s->format->format, s->pixels, s->pitch, SDL_PIXELFORMAT_ABGR8888, frame, s->w * 4);
		frame_w = s->w;
		frame_h = s->h;
	}
	pthread_mutex_unlock(&lock);
}

int SDL_UpdateWindowSurface(SDL_Window *window)
{
	static int (*real)(SDL_Window *);
	if(!real)
		real = (int (*)(SDL_Window *))dlsym(RTLD_NEXT, "SDL_UpdateWindowSurface");
	copy_surface(window);
	return real(window);
}

int SDL_UpdateWindowSurfaceRects(SDL_Window *window, const SDL_Rect *rects, int count)
{
	static int (*real)(SDL_Window *, const SDL_Rect *, int);
	if(!real)
		real = (int (*)(SDL_Window *, const SDL_Rect *, int))dlsym(RTLD_NEXT, "SDL_UpdateWindowSurfaceRects");
	copy_surface(window);
	return real(window, rects, count);
}

static int push_key(const char *name)
{
	SDL_Keycode (*key_from_name)(const char *) = (SDL_Keycode(*)(const char *))sym("SDL_GetKeyFromName");
	SDL_Scancode (*scancode_from_key)(SDL_Keycode) = (SDL_Scancode(*)(SDL_Keycode))sym("SDL_GetScancodeFromKey");
	int (*push)(SDL_Event *) = (int (*)(SDL_Event *))sym("SDL_PushEvent");
	SDL_Keycode key = key_from_name(name);
	if(key == SDLK_UNKNOWN)
	{
		fprintf(stderr, "gpu-offscreen: unknown key %s\n", name);
		return 0;
	}
	SDL_Event e;
	memset(&e, 0, sizeof e);
	e.type = SDL_KEYDOWN;
	e.key.state = SDL_PRESSED;
	e.key.keysym.sym = key;
	e.key.keysym.scancode = scancode_from_key(key);
	push(&e);
	e.type = SDL_KEYUP;
	e.key.state = SDL_RELEASED;
	push(&e);
	return 1;
}

static int write_shot(const char *path)
{
	int ok = 0;
	pthread_mutex_lock(&lock);
	FILE *f = frame ? fopen(path, "wb") : NULL;
	if(f)
	{
		fprintf(f, "P6\n%d %d\n255\n", frame_w, frame_h);
		for(size_t i = 0; i < (size_t)frame_w * (size_t)frame_h; i++)
			fwrite(frame + i * 4, 1, 3, f);
		ok = fclose(f) == 0;
	}
	pthread_mutex_unlock(&lock);
	if(!ok)
		fprintf(stderr, "gpu-offscreen: no frame written to %s\n", path);
	return ok;
}

static void *commands(void *arg)
{
	const char *fifo = arg;
	const char *log_path = getenv("GPU_OFFSCREEN_LOG");
	char line[4096];
	for(;;)
	{
		FILE *in = fopen(fifo, "r");
		if(!in)
		{
			if(errno == EINTR)
				continue;
			return NULL;
		}
		while(fgets(line, sizeof line, in))
		{
			line[strcspn(line, "\r\n")] = 0;
			int ok = 0;
			if(!strncmp(line, "key ", 4))
				ok = push_key(line + 4);
			else if(!strncmp(line, "shot ", 5))
				ok = write_shot(line + 5);
			else
				fprintf(stderr, "gpu-offscreen: unknown command %s\n", line);
			FILE *log = log_path ? fopen(log_path, "a") : NULL;
			if(log)
			{
				fprintf(log, "%s %s\n", ok ? "done" : "failed", line);
				fclose(log);
			}
		}
		fclose(in);
	}
}

__attribute__((constructor)) static void start(void)
{
	const char *fifo = getenv("GPU_OFFSCREEN_FIFO");
	if(!fifo)
		return;
	pthread_t thread;
	pthread_attr_t attr;
	pthread_attr_init(&attr);
	pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED);
	pthread_create(&thread, &attr, commands, (void *)fifo);
	pthread_attr_destroy(&attr);
}
