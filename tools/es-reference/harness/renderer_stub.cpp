// Display-less replacement of ES's OpenGL renderer backend
// (es-core/src/renderers/Renderer_GL21.cpp) for the differential harness.
// Textures get increasing fake ids and drawing does nothing, so fonts,
// texture data and components can be exercised without a GL context.
#include "renderers/Renderer.h"
#include "math/Transform4x4f.h"
#include <cstddef>
#include <vector>

namespace Renderer
{
	static unsigned int nextTexture = 1;

	unsigned int convertColor(const unsigned int _color)
	{
		// RGBA -> ABGR, as Renderer_GL21 does.
		const unsigned char r = ((_color & 0xff000000) >> 24) & 255;
		const unsigned char g = ((_color & 0x00ff0000) >> 16) & 255;
		const unsigned char b = ((_color & 0x0000ff00) >>  8) & 255;
		const unsigned char a = ((_color & 0x000000ff)      ) & 255;
		return ((a << 24) | (b << 16) | (g << 8) | (r));
	}

	unsigned int getWindowFlags() { return 0; }
	void setupWindow() { }
	void createContext() { }
	void destroyContext() { }

	// The pixels of the last RGBA texture created (texture.svgpixels).
	std::vector<unsigned char> lastTexturePixels;

	unsigned int createTexture(const Texture::Type type, const bool, const bool, const unsigned int width, const unsigned int height, const void* data)
	{
		if(type == Texture::RGBA && data)
		{
			const unsigned char* bytes = (const unsigned char*)data;
			lastTexturePixels.assign(bytes, bytes + (std::size_t)width * height * 4);
		}
		else
			lastTexturePixels.clear();
		return nextTexture++;
	}

	void destroyTexture(const unsigned int) { }
	void updateTexture(const unsigned int, const Texture::Type, const unsigned int, const unsigned, const unsigned int, const unsigned int, const void*) { }
	void bindTexture(const unsigned int) { }
	void drawLines(const Vertex*, const unsigned int, const Blend::Factor, const Blend::Factor) { }
	void drawTriangleStrips(const Vertex*, const unsigned int, const Blend::Factor, const Blend::Factor) { }
	void setProjection(const Transform4x4f&) { }
	void setMatrix(const Transform4x4f&) { }
	void setViewport(const Rect&) { }
	void setScissor(const Rect&) { }
	void setSwapInterval() { }
	void swapBuffers() { }

} // Renderer::
