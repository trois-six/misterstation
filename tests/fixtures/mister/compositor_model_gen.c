/* Prints reference values of the MiSTerStation menu core C model
 * (model/mst_ref.c) into compositor_model.txt, for the Rust port of the
 * compositor ABI (src/app/mister/compositor/abi.rs). Build it against the
 * menu core repository: cc -std=c99 gen.c ../model/mst_ref.c -I../model */
#include <stdio.h>
#include <string.h>
#include "mst_ref.h"

static uint32_t rng = 12345;
static uint32_t next(void) { rng = rng * 1103515245u + 12345u; return rng >> 8; }

static void desc_line(const char *name, const struct mst_desc *d)
{
	uint8_t raw[MST_DESC_SIZE];
	mst_desc_pack(d, raw);
	printf("desc %s", name);
	for (int i = 0; i < (int)MST_DESC_SIZE; i += 4)
		printf(" %08x", raw[i] | raw[i + 1] << 8 | raw[i + 2] << 16 | (uint32_t)raw[i + 3] << 24);
	printf("\n");
}

/* ---- frames of the background layer, nearest and bilinear ------------- */

/* a small DDR: the table, and one source picture in the cores' DDR3 */
#define SRC_ADDR 0x24000100u
#define SRC_W 7u
#define SRC_H 6u
#define OUT_W 12u
#define OUT_H 8u
static uint8_t ddr_desc[MST_DESC_SIZE];
static uint8_t ddr_src[SRC_W * SRC_H * 4];

static uint8_t ddr_rd(void *ctx, uint32_t addr)
{
	(void)ctx;
	if (addr >= MST_DESC_ADDR && addr < MST_DESC_ADDR + MST_DESC_SIZE)
		return ddr_desc[addr - MST_DESC_ADDR];
	if (addr >= SRC_ADDR && addr < SRC_ADDR + sizeof ddr_src)
		return ddr_src[addr - SRC_ADDR];
	return 0;
}

static void hex_line(const char *kind, const char *name, const uint8_t *p, size_t n)
{
	printf("%s %s ", kind, name);
	for (size_t i = 0; i < n; i++)
		printf("%02x", p[i]);
	printf("\n");
}

/* the frame the core composes with only `bg` (and bg_color) on a 12x8
 * output whose framebuffer Main shows: the table, the source and the
 * frame (RGB bytes) */
static void bg_frame(const char *name, const struct mst_rgb_layer *bg)
{
	struct mst_desc d;
	struct mst_frame f;
	static struct mst_config cfg;
	static uint8_t rgb[OUT_W * OUT_H * 3];
	memset(&d, 0, sizeof d);
	d.seq = 8;
	d.flags = MST_FLAG_ENABLE;
	d.bg_color = 0x203040;
	d.bg = *bg;
	desc_line(name, &d);
	mst_desc_pack(&d, ddr_desc);
	memset(&f, 0, sizeof f);
	f.out_w = OUT_W;
	f.out_h = OUT_H;
	f.fb_shown = 1;
	f.lfb.en = 1;
	f.lfb.fmt = 6;
	f.lfb.base = 0x22000000;
	f.lfb.width = OUT_W;
	f.lfb.height = OUT_H;
	f.lfb.stride = OUT_W * 4;
	f.lfb.hmax = OUT_W - 1;
	f.lfb.vmax = OUT_H - 1;
	f.rd = ddr_rd;
	mst_ref_config(&f, NULL, &cfg);
	mst_ref_compose(&f, &cfg, rgb);
	hex_line("frame", name, rgb, sizeof rgb);
}

static void bg_frames(void)
{
	struct mst_rgb_layer l;
	for (size_t i = 0; i < sizeof ddr_src; i++)
		ddr_src[i] = (uint8_t)next();
	hex_line("src", "ddr3", ddr_src, sizeof ddr_src);

	/* a camera page at 1:1, a fraction of a pixel in: XRGB8888 */
	memset(&l, 0, sizeof l);
	l.enable = 1; l.bilinear = 1; l.fmt = MST_FMT_XRGB8888; l.opacity = 255;
	l.base = SRC_ADDR; l.stride = SRC_W * 4; l.src_w = SRC_W; l.src_h = SRC_H;
	l.dst_x = 1; l.dst_y = 1; l.dst_w = 10; l.dst_h = 6;
	l.step_x = 0x10000; l.step_y = 0x10000; l.offs_x = 0x4C00; l.offs_y = 0x2A00;
	bg_frame("bl_xrgb", &l);
	/* the same positions, whole pixels: the nearest picture, bit for bit */
	l.offs_x = 0x20000; l.offs_y = 0x10000;
	bg_frame("bl_whole", &l);
	l.bilinear = 0;
	bg_frame("nr_whole", &l);
	/* nearest at a fraction: the pixel the fraction falls in */
	l.offs_x = 0x4C00; l.offs_y = 0x2A00;
	bg_frame("nr_xrgb", &l);
	/* the 16-bit formats, decoded before the interpolation */
	l.bilinear = 1; l.fmt = MST_FMT_RGB565; l.stride = SRC_W * 2;
	bg_frame("bl_565", &l);
	l.fmt = MST_FMT_ARGB1555;
	bg_frame("bl_1555", &l);
	/* straight and premultiplied alpha, the layer's opacity, red and blue
	 * swapped */
	l.fmt = MST_FMT_ARGB8888; l.stride = SRC_W * 4; l.opacity = 200;
	l.offs_x = 0x8000; l.offs_y = 0x8000;
	bg_frame("bl_argb", &l);
	l.fmt = MST_FMT_PARGB8888; l.opacity = 255; l.swap_rb = 1;
	bg_frame("bl_pargb", &l);
	/* a zoom, the whole output, clamped at the source's edges (a
	 * position left of and above it) */
	l.fmt = MST_FMT_XRGB8888; l.swap_rb = 0;
	l.dst_x = 0; l.dst_y = 0; l.dst_w = OUT_W; l.dst_h = OUT_H;
	l.step_x = 0x9000; l.step_y = 0xB000; l.offs_x = -0x18000; l.offs_y = -0x4000;
	bg_frame("bl_zoom", &l);
	mst_scale_centered(SRC_W, OUT_W, &l.step_x, &l.offs_x);
	mst_scale_centered(SRC_H, OUT_H, &l.step_y, &l.offs_y);
	bg_frame("bl_centered", &l);
}

/* ---- the four layers -------------------------------------------------- */

/* a DDR of regions: the table, layer 2's descriptor, the pictures of the
 * cores' DDR3, a UI picture and the video's planes in BUF1 */
#define PICTURES 0x2A000000u
#define PICTURES_SIZE 0x2000u
#define L_OUT_W 32u
#define L_OUT_H 12u
#define L_UI (MST_BUF1_ADDR)
#define L_VY (MST_BUF1_ADDR + 0x1000u)
#define L_VU (MST_BUF1_ADDR + 0x1100u)
#define L_VV (MST_BUF1_ADDR + 0x1200u)
static uint8_t m_pictures[PICTURES_SIZE];
static uint8_t m_ui[L_OUT_W * L_OUT_H * 4];
static uint8_t m_v[3][0x100];
static uint8_t ddr_l2[MST_L2_SIZE];

static uint8_t layers_rd(void *ctx, uint32_t a)
{
	(void)ctx;
	if (a >= MST_DESC_ADDR && a < MST_DESC_ADDR + MST_DESC_SIZE)
		return ddr_desc[a - MST_DESC_ADDR];
	if (a >= MST_L2_ADDR && a < MST_L2_ADDR + MST_L2_SIZE)
		return ddr_l2[a - MST_L2_ADDR];
	if (a >= PICTURES && a < PICTURES + sizeof m_pictures)
		return m_pictures[a - PICTURES];
	if (a >= L_UI && a < L_UI + sizeof m_ui)
		return m_ui[a - L_UI];
	for (uint32_t k = 0; k < 3; k++)
		if (a >= L_VY + 0x100u * k && a < L_VY + 0x100u * (k + 1))
			return m_v[k][a - L_VY - 0x100u * k];
	return 0;
}

/* the frame of table d: the table, layer 2's descriptor when it has one,
 * the state and the frame */
static void layer_frame(const char *name, struct mst_desc *d)
{
	struct mst_frame f;
	static struct mst_config cfg;
	static uint8_t rgb[L_OUT_W * L_OUT_H * 3];

	d->seq = 10;
	desc_line(name, d);
	mst_desc_pack(d, ddr_desc);
	/* written whatever the flag: the core reads it only with it */
	mst_layer2_pack(d, ddr_l2);
	if (d->layer2.enable)
		hex_line("l2", name, ddr_l2, MST_L2_SIZE);
	memset(&f, 0, sizeof f);
	f.out_w = L_OUT_W;
	f.out_h = L_OUT_H;
	f.fb_shown = 1;
	f.lfb.en = 1;
	f.lfb.fmt = 6;
	f.lfb.base = 0x22000000;
	f.lfb.width = L_OUT_W;
	f.lfb.height = L_OUT_H;
	f.lfb.stride = L_OUT_W * 4;
	f.lfb.hmax = L_OUT_W - 1;
	f.lfb.vmax = L_OUT_H - 1;
	f.rd = layers_rd;
	mst_ref_config(&f, NULL, &cfg);
	mst_ref_compose(&f, &cfg, rgb);
	printf("state %s %08x\n", name, cfg.state);
	hex_line("frame", name, rgb, sizeof rgb);
}

/* a table of bg_color only */
static struct mst_desc empty_desc(void)
{
	struct mst_desc d;
	memset(&d, 0, sizeof d);
	d.flags = MST_FLAG_ENABLE;
	d.bg_color = 0x405060;
	return d;
}

/* the premultiplied UI over the whole output */
static void set_ui(struct mst_desc *d)
{
	d->ui.enable = 1; d->ui.fmt = MST_FMT_PARGB8888; d->ui.opacity = 255;
	d->ui.base = L_UI; d->ui.stride = L_OUT_W * 4; d->ui.src_w = L_OUT_W; d->ui.src_h = L_OUT_H;
	d->ui.dst_w = L_OUT_W; d->ui.dst_h = L_OUT_H; d->ui.step_x = d->ui.step_y = 0x10000;
	d->ui.offs_x = d->ui.offs_y = 0x8000;
}

/* a translucent 16x12 video scaled to 20x8 */
static void set_video(struct mst_desc *d)
{
	d->video.enable = 1; d->video.opacity = 200;
	d->video.base_y = L_VY; d->video.base_u = L_VU; d->video.base_v = L_VV;
	d->video.stride_y = 16; d->video.stride_c = 8; d->video.src_w = 16; d->video.src_h = 12;
	d->video.dst_x = 4; d->video.dst_y = 2; d->video.dst_w = 20; d->video.dst_h = 8;
	mst_scale_centered(16, 20, &d->video.step_x, &d->video.offs_x);
	mst_scale_centered(12, 8, &d->video.step_y, &d->video.offs_y);
	d->video.cstep_x = d->video.step_x / 2; d->video.coffs_x = d->video.offs_x / 2;
	d->video.cstep_y = d->video.step_y / 2; d->video.coffs_y = d->video.offs_y / 2 - 16384;
	d->video.csc = mst_csc_bt601_limited;
}

static void layer_frames(void)
{
	struct mst_desc d;

	for (size_t i = 0; i < sizeof m_pictures; i++)
		m_pictures[i] = (uint8_t)next();
	for (size_t i = 0; i < sizeof m_ui; i += 4) {
		/* premultiplied UI: some opaque, some clear, some between */
		uint8_t a = (uint8_t)(i % 12 == 0 ? 255 : i % 12 == 4 ? 0 : next());
		m_ui[i + 3] = a;
		for (int c = 0; c < 3; c++)
			m_ui[i + c] = (uint8_t)((next() & 255) * a / 255);
	}
	for (int k = 0; k < 3; k++)
		for (size_t i = 0; i < sizeof m_v[k]; i++)
			m_v[k][i] = (uint8_t)next();
	hex_line("mem", "pictures", m_pictures, sizeof m_pictures);
	hex_line("mem", "ui", m_ui, sizeof m_ui);
	hex_line("mem", "video_y", m_v[0], sizeof m_v[0]);
	hex_line("mem", "video_u", m_v[1], sizeof m_v[1]);
	hex_line("mem", "video_v", m_v[2], sizeof m_v[2]);

	/* the background (the UI's picture, opaque, a fraction in, bilinear),
	 * the video and the UI; then with VIDEO_ABOVE_UI */
	d = empty_desc();
	d.bg.enable = 1; d.bg.fmt = MST_FMT_XRGB8888; d.bg.opacity = 255; d.bg.bilinear = 1;
	d.bg.base = L_UI; d.bg.stride = L_OUT_W * 4; d.bg.src_w = L_OUT_W; d.bg.src_h = L_OUT_H;
	d.bg.dst_w = L_OUT_W; d.bg.dst_h = L_OUT_H; d.bg.step_x = d.bg.step_y = 0x10000;
	d.bg.offs_x = 0x6000;
	set_video(&d);
	set_ui(&d);
	layer_frame("layers", &d);
	d.flags |= MST_FLAG_VIDEO_ABOVE_UI;
	layer_frame("video_above", &d);
	/* no layer: bg_color */
	d = empty_desc();
	layer_frame("empty", &d);
}

/* Layer 2, the background's twin right over it. A cross-fade: an 8x5
 * XRGB8888 picture in the background fading out, another in layer 2
 * fading in, stretched to the screen, layer 2 three pixels into its
 * slide; under the premultiplied UI and a video; layer 2 swapped and
 * premultiplied, cut by its offset at the left edge, with VIDEO_ABOVE_UI;
 * without its flag (ignored); outside the regions (state bit 15) */
static void layer2_frames(void)
{
	struct mst_desc d;
	struct mst_rgb_layer pic;

	memset(&pic, 0, sizeof pic);
	pic.enable = 1; pic.fmt = MST_FMT_XRGB8888; pic.bilinear = 1;
	pic.base = PICTURES + 0x100; pic.stride = 8 * 4; pic.src_w = 8; pic.src_h = 5;
	pic.dst_w = L_OUT_W; pic.dst_h = L_OUT_H;
	mst_scale_centered(8, L_OUT_W, &pic.step_x, &pic.offs_x);
	mst_scale_centered(5, L_OUT_H, &pic.step_y, &pic.offs_y);

	d = empty_desc();
	d.flags |= MST_FLAG_LAYER2;
	d.bg = pic; d.bg.opacity = 0x77;
	d.layer2 = pic; d.layer2.base = PICTURES + 0x400; d.layer2.opacity = 0x87;
	d.layer2.dst_x = 3; d.layer2.dst_w = L_OUT_W - 3;
	layer_frame("l2_fade", &d);

	set_ui(&d);
	set_video(&d);
	layer_frame("l2_under", &d);

	d.flags |= MST_FLAG_VIDEO_ABOVE_UI;
	d.bg.base = PICTURES + 0x400; d.bg.opacity = 255;
	d.layer2.base = PICTURES + 0x100; d.layer2.opacity = 0x40;
	d.layer2.fmt = MST_FMT_PARGB8888; d.layer2.swap_rb = 1;
	d.layer2.dst_x = 0; d.layer2.dst_w = L_OUT_W - 2;
	d.layer2.offs_x = pic.offs_x + 2 * (int32_t)pic.step_x;
	layer_frame("l2_swapped", &d);

	d.flags &= ~(MST_FLAG_VIDEO_ABOVE_UI | MST_FLAG_LAYER2);
	layer_frame("l2_noflag", &d);

	d.flags |= MST_FLAG_LAYER2;
	d.layer2.base = 0x21000000u;
	layer_frame("l2_out", &d);
}

int main(void)
{
	static const uint32_t pairs[][2] = { {320, 960}, {240, 720}, {640, 1920}, {360, 1080}, {960, 1920},
		{540, 1080}, {1280, 640}, {720, 360}, {1, 1}, {7, 3}, {3, 7}, {2032, 1}, {1, 4095}, {639, 1917},
		{480, 1920}, {270, 1080}, {100, 333} };
	for (unsigned i = 0; i < sizeof pairs / sizeof pairs[0]; i++) {
		uint32_t step; int32_t offs;
		mst_scale_centered(pairs[i][0], pairs[i][1], &step, &offs);
		printf("centered %u %u %u %d\n", pairs[i][0], pairs[i][1], step, offs);
		mst_scale_nearest(pairs[i][0], pairs[i][1], &step, &offs);
		printf("nearest %u %u %u %d\n", pairs[i][0], pairs[i][1], step, offs);
	}
	for (int i = 0; i < 400; i++) {
		uint8_t s = next(), d = next(), a = next(), op = next();
		if (i % 7 == 0) a = 255;
		if (i % 11 == 0) a = 0;
		if (i % 5 == 0) op = 255;
		printf("blend %u %u %u %u %u %u\n", s, d, a, op, mst_blend(s, d, a, op, 0), mst_blend(s, d, a, op, 1));
	}
	for (int i = 0; i < 200; i++) {
		uint8_t a = next(), b = next(), c = next(), d = next(), fx = next(), fy = next();
		printf("bilinear %u %u %u %u %u %u %u\n", a, b, c, d, fx, fy, mst_bilinear(a, b, c, d, fx, fy));
	}
	const struct mst_csc *m[3] = { &mst_csc_bt601_limited, &mst_csc_bt709_limited, &mst_csc_bt601_full };
	for (int k = 0; k < 3; k++)
		for (int i = 0; i < 150; i++) {
			uint8_t y = next(), u = next(), v = next(), rgb[3];
			if (i == 0) { y = 0; u = 0; v = 0; }
			if (i == 1) { y = 255; u = 255; v = 255; }
			if (i == 2) { y = 16; u = 128; v = 128; }
			if (i == 3) { y = 235; u = 128; v = 128; }
			mst_yuv_to_rgb(m[k], y, u, v, rgb);
			printf("yuv %d %u %u %u %u %u %u\n", k, y, u, v, rgb[0], rgb[1], rgb[2]);
		}
	static const int32_t accs[] = { -1, -65536, 0, 1, 32767, 32768, 65535, 65536, 0x7FFFFFFF, 0x12345, 0x50000, 0x4FFFF, 0x31234 };
	static const uint32_t ns[] = { 1, 4, 5, 6 };
	for (unsigned i = 0; i < sizeof accs / sizeof accs[0]; i++)
		for (unsigned j = 0; j < 4; j++) {
			uint32_t i0, i1; uint8_t f;
			mst_bilinear_index(accs[i], ns[j], &i0, &i1, &f);
			printf("index %d %u %u %u %u %u\n", accs[i], ns[j], mst_nearest_index(accs[i], ns[j]), i0, i1, f);
		}

	/* descriptors */
	struct mst_desc d;
	memset(&d, 0, sizeof d);
	d.seq = 2;
	d.flags = MST_FLAG_ENABLE;
	d.lfb_guard = 960 | 540u << 16;
	d.ui.enable = 1; d.ui.follow_lfb = 1; d.ui.fmt = MST_FMT_XRGB8888; d.ui.opacity = 255;
	desc_line("ui", &d);

	memset(&d, 0, sizeof d);
	d.seq = 0x1234;
	d.flags = MST_FLAG_ENABLE | MST_FLAG_VIDEO_ABOVE_UI;
	d.bg_color = 0xFF202040;
	d.lfb_guard = 1920 | 1080u << 16;
	d.ui.enable = 1; d.ui.follow_lfb = 1; d.ui.fmt = MST_FMT_PARGB8888; d.ui.opacity = 200; d.ui.swap_rb = 1;
	d.ui.base = 0x22001000; d.ui.stride = 7680; d.ui.src_w = 1920; d.ui.src_h = 1080;
	d.ui.dst_x = 10; d.ui.dst_y = 20; d.ui.dst_w = 1900; d.ui.dst_h = 1060;
	d.ui.step_x = 0x10000; d.ui.step_y = 0x10000; d.ui.offs_x = -0x8000; d.ui.offs_y = 0x12345;
	d.bg.enable = 1; d.bg.fmt = MST_FMT_RGB565; d.bg.opacity = 255;
	d.bg.base = MST_BUF0_ADDR; d.bg.stride = 960; d.bg.src_w = 480; d.bg.src_h = 270;
	d.bg.dst_w = 1920; d.bg.dst_h = 1080;
	mst_scale_nearest(480, 1920, &d.bg.step_x, &d.bg.offs_x);
	mst_scale_nearest(270, 1080, &d.bg.step_y, &d.bg.offs_y);
	d.video.enable = 1; d.video.opacity = 160;
	d.video.base_y = MST_BUF1_ADDR; d.video.base_u = MST_BUF1_ADDR + 0x20000; d.video.base_v = MST_BUF1_ADDR + 0x30000;
	d.video.stride_y = 320; d.video.stride_c = 160; d.video.src_w = 320; d.video.src_h = 240;
	d.video.dst_x = 200; d.video.dst_y = 150; d.video.dst_w = 960; d.video.dst_h = 720;
	mst_scale_centered(320, 960, &d.video.step_x, &d.video.offs_x);
	mst_scale_centered(240, 720, &d.video.step_y, &d.video.offs_y);
	d.video.cstep_x = d.video.step_x / 2; d.video.coffs_x = d.video.offs_x / 2;
	d.video.cstep_y = d.video.step_y / 2; d.video.coffs_y = d.video.offs_y / 2 - 16384;
	d.video.csc = mst_csc_bt709_limited;
	desc_line("all", &d);

	d.video.csc = mst_csc_bt601_full;
	d.flags = 0;
	d.seq = 0xFFFFFFFE;
	desc_line("full", &d);

	bg_frames();
	layer_frames();
	layer2_frames();
	return 0;
}
