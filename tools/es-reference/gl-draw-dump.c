/*
 * Draw-call dump for the reference EmulationStation (Renderer_GL21),
 * loaded with LD_PRELOAD by run-es-headless.sh when ES_GL_DUMP names a
 * directory.
 *
 * Every SDL_GL_SwapWindow (one per ES frame) rewrites $ES_GL_DUMP/frame.txt
 * with the draw calls of the frame just swapped, so the file holds the
 * last frame once ES is stopped: per glDrawArrays the primitive, the bound
 * texture (id, size, minification filter), the modelview matrix ES loaded
 * (translation, scale and the rotation terms, after Renderer::setMatrix's
 * rounding), the scissor box (GL's bottom-left origin) and every vertex
 * (position, texture coordinates, color as the 32-bit value ES stores,
 * 0xAABBGGRR). Each RGBA texture wider than 64 texels is written once,
 * when uploaded, to $ES_GL_DUMP/tex-ID-WxH.rgba (rows bottom-up, as ES
 * uploads them). This gives the exact sizes, positions and texture
 * coordinates ES draws with, to compare with MiSTerStation's.
 *
 *   cc -O1 -shared -fPIC -o gl-draw-dump.so gl-draw-dump.c -ldl
 */
#define _GNU_SOURCE
#include <GL/gl.h>
#include <dlfcn.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* ES's Renderer::Vertex */
typedef struct
{
	float x, y, u, v;
	unsigned int col;
} Vertex;

#define MAX_TEXTURES 65536

static char *buf;
static size_t len, cap;
static int tex_w[MAX_TEXTURES], tex_h[MAX_TEXTURES], tex_min[MAX_TEXTURES];
static GLuint bound;
static GLenum matrix_mode;
static const Vertex *vertices;
static float modelview[16];
static int scissor[4], scissor_on;

static void out(const char *fmt, ...) __attribute__((format(printf, 1, 2)));
static void out(const char *fmt, ...)
{
	char tmp[512];
	va_list ap;
	va_start(ap, fmt);
	int n = vsnprintf(tmp, sizeof tmp, fmt, ap);
	va_end(ap);
	if(n < 0)
		return;
	if((size_t)n >= sizeof tmp)
		n = sizeof tmp - 1;
	if(len + (size_t)n > cap)
	{
		cap = (cap + (size_t)n) * 2;
		buf = realloc(buf, cap);
		if(!buf)
			abort();
	}
	memcpy(buf + len, tmp, (size_t)n);
	len += (size_t)n;
}

#define REAL(name, ret, args) \
	static ret(*real_##name) args; \
	if(!real_##name) \
		real_##name = (ret(*) args)dlsym(RTLD_NEXT, #name)

void glBindTexture(GLenum target, GLuint id)
{
	REAL(glBindTexture, void, (GLenum, GLuint));
	bound = id;
	real_glBindTexture(target, id);
}

void glTexParameterf(GLenum target, GLenum name, GLfloat value)
{
	REAL(glTexParameterf, void, (GLenum, GLenum, GLfloat));
	if(name == GL_TEXTURE_MIN_FILTER && bound < MAX_TEXTURES)
		tex_min[bound] = (int)value;
	real_glTexParameterf(target, name, value);
}

void glTexImage2D(GLenum target, GLint level, GLint internal, GLsizei w, GLsizei h, GLint border, GLenum format,
	GLenum type, const void *data)
{
	REAL(glTexImage2D, void, (GLenum, GLint, GLint, GLsizei, GLsizei, GLint, GLenum, GLenum, const void *));
	if(bound < MAX_TEXTURES)
	{
		tex_w[bound] = w;
		tex_h[bound] = h;
	}
	const char *dir = getenv("ES_GL_DUMP");
	if(dir && data && format == GL_RGBA && w > 64)
	{
		char name[4096];
		snprintf(name, sizeof name, "%s/tex-%u-%dx%d.rgba", dir, bound, w, h);
		FILE *f = fopen(name, "wb");
		if(f)
		{
			fwrite(data, 4, (size_t)w * (size_t)h, f);
			fclose(f);
		}
	}
	real_glTexImage2D(target, level, internal, w, h, border, format, type, data);
}

void glMatrixMode(GLenum mode)
{
	REAL(glMatrixMode, void, (GLenum));
	matrix_mode = mode;
	real_glMatrixMode(mode);
}

void glLoadMatrixf(const GLfloat *m)
{
	REAL(glLoadMatrixf, void, (const GLfloat *));
	if(matrix_mode == GL_MODELVIEW)
		memcpy(modelview, m, sizeof modelview);
	real_glLoadMatrixf(m);
}

void glVertexPointer(GLint size, GLenum type, GLsizei stride, const void *pointer)
{
	REAL(glVertexPointer, void, (GLint, GLenum, GLsizei, const void *));
	vertices = pointer;
	real_glVertexPointer(size, type, stride, pointer);
}

void glScissor(GLint x, GLint y, GLsizei w, GLsizei h)
{
	REAL(glScissor, void, (GLint, GLint, GLsizei, GLsizei));
	scissor[0] = x;
	scissor[1] = y;
	scissor[2] = w;
	scissor[3] = h;
	real_glScissor(x, y, w, h);
}

void glEnable(GLenum cap_)
{
	REAL(glEnable, void, (GLenum));
	if(cap_ == GL_SCISSOR_TEST)
		scissor_on = 1;
	real_glEnable(cap_);
}

void glDisable(GLenum cap_)
{
	REAL(glDisable, void, (GLenum));
	if(cap_ == GL_SCISSOR_TEST)
		scissor_on = 0;
	real_glDisable(cap_);
}

void glDrawArrays(GLenum mode, GLint first, GLsizei count)
{
	REAL(glDrawArrays, void, (GLenum, GLint, GLsizei));
	unsigned t = bound < MAX_TEXTURES ? bound : 0;
	out("draw mode %d n %d tex %u %dx%d min %s mv t(%.9g %.9g) s(%.9g %.9g) r(%.9g %.9g)", mode, count, bound,
		tex_w[t], tex_h[t], tex_min[t] == GL_LINEAR ? "linear" : "nearest", modelview[12], modelview[13],
		modelview[0], modelview[5], modelview[1], modelview[4]);
	if(scissor_on)
		out(" scissor %d %d %d %d", scissor[0], scissor[1], scissor[2], scissor[3]);
	out("\n");
	for(GLint i = first; vertices && i < first + count; i++)
		out("  v %.9g %.9g  t %.9g %.9g  c %08x\n", vertices[i].x, vertices[i].y, vertices[i].u, vertices[i].v,
			vertices[i].col);
	real_glDrawArrays(mode, first, count);
}

void SDL_GL_SwapWindow(void *window)
{
	REAL(SDL_GL_SwapWindow, void, (void *));
	const char *dir = getenv("ES_GL_DUMP");
	if(dir)
	{
		char name[4096];
		snprintf(name, sizeof name, "%s/frame.txt", dir);
		FILE *f = fopen(name, "w");
		if(f)
		{
			fwrite(buf, 1, len, f);
			fclose(f);
		}
	}
	len = 0;
	real_SDL_GL_SwapWindow(window);
}
