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

/* ---- ABI 1.5: frames of the background layer, nearest and bilinear ---- */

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

/* ---- ABI 1.6: the sprite layer, with the other three layers ---------- */

/* a DDR of regions: the table, the sprite block (from 0x28000000, after
 * MiSTerStation's camera pages), the sprites' sources after it, a UI
 * picture and the video's planes in BUF1 */
#define SPR_BLOCK 0x28000000u
#define SPR_SRC (SPR_BLOCK + 0x2000u)
#define SPR_SRC_SIZE 0x2000u
#define S_OUT_W 32u
#define S_OUT_H 12u
#define S_UI (MST_BUF1_ADDR)
#define S_VY (MST_BUF1_ADDR + 0x1000u)
#define S_VU (MST_BUF1_ADDR + 0x1100u)
#define S_VV (MST_BUF1_ADDR + 0x1200u)
static uint8_t s_block[MST_SPR_PAL_OFF + MST_SPR_PAL_MAX * MST_SPR_PAL_SIZE];
static uint8_t s_src[SPR_SRC_SIZE];
static uint8_t s_ui[S_OUT_W * S_OUT_H * 4];
static uint8_t s_v[3][0x100];
/* 1.7: layer 2's descriptor at MST_L2_ADDR */
static uint8_t ddr_l2[MST_L2_SIZE];

static uint8_t spr_rd(void *ctx, uint32_t a)
{
	(void)ctx;
	if (a >= MST_DESC_ADDR && a < MST_DESC_ADDR + MST_DESC_SIZE)
		return ddr_desc[a - MST_DESC_ADDR];
	if (a >= MST_L2_ADDR && a < MST_L2_ADDR + MST_L2_SIZE)
		return ddr_l2[a - MST_L2_ADDR];
	if (a >= SPR_BLOCK && a < SPR_BLOCK + sizeof s_block)
		return s_block[a - SPR_BLOCK];
	if (a >= SPR_SRC && a < SPR_SRC + sizeof s_src)
		return s_src[a - SPR_SRC];
	if (a >= S_UI && a < S_UI + sizeof s_ui)
		return s_ui[a - S_UI];
	for (uint32_t k = 0; k < 3; k++)
		if (a >= S_VY + 0x100u * k && a < S_VY + 0x100u * (k + 1))
			return s_v[k][a - S_VY - 0x100u * k];
	return 0;
}

/* a 5x4 sprite of format fmt from the sources (`src` bytes in) shown at
 * (x, y) in a w x h rectangle, nearest */
static struct mst_sprite spr_at(unsigned fmt, uint32_t x, uint32_t y, uint32_t w, uint32_t h, uint32_t src)
{
	struct mst_sprite s;
	memset(&s, 0, sizeof s);
	s.enable = 1; s.fmt = fmt; s.opacity = 255;
	s.base = SPR_SRC + src; s.src_w = 5; s.src_h = 4;
	s.stride = (5 * mst_sprite_bpp(fmt) + 7) & ~7u;
	s.dst_x = x; s.dst_y = y; s.dst_w = w; s.dst_h = h;
	mst_scale_nearest(s.src_w, w, &s.step_x, &s.offs_x);
	mst_scale_nearest(s.src_h, h, &s.step_y, &s.offs_y);
	return s;
}

/* the frame of table d with sprites s[0..n-1] in the block: the packed
 * sprites (`spr` lines), the table, the state and the frame */
static void spr_frame(const char *name, struct mst_desc *d, const struct mst_sprite *s, unsigned n)
{
	struct mst_frame f;
	static struct mst_config cfg;
	static uint8_t rgb[S_OUT_W * S_OUT_H * 3];
	char sname[64];

	memset(s_block, 0, MST_SPR_PAL_OFF);
	for (unsigned i = 0; i < n; i++) {
		mst_sprite_pack(&s[i], s_block + i * MST_SPR_SIZE);
		/* (the disabled ones stay zero in the block) */
		if (!s[i].enable)
			memset(s_block + i * MST_SPR_SIZE, 0, MST_SPR_SIZE);
		if (!s[i].enable)
			continue;
		snprintf(sname, sizeof sname, "%s.%u", name, i);
		hex_line("spr", sname, s_block + i * MST_SPR_SIZE, MST_SPR_SIZE);
	}
	d->seq = 10;
	desc_line(name, d);
	mst_desc_pack(d, ddr_desc);
	/* 1.7: layer 2's 64 bytes, written whatever the flag (the core reads
	 * them only with it) */
	mst_layer2_pack(d, ddr_l2);
	if (d->layer2.enable)
		hex_line("l2", name, ddr_l2, MST_L2_SIZE);
	memset(&f, 0, sizeof f);
	f.out_w = S_OUT_W;
	f.out_h = S_OUT_H;
	f.fb_shown = 1;
	f.lfb.en = 1;
	f.lfb.fmt = 6;
	f.lfb.base = 0x22000000;
	f.lfb.width = S_OUT_W;
	f.lfb.height = S_OUT_H;
	f.lfb.stride = S_OUT_W * 4;
	f.lfb.hmax = S_OUT_W - 1;
	f.lfb.vmax = S_OUT_H - 1;
	f.rd = spr_rd;
	mst_ref_config(&f, NULL, &cfg);
	mst_ref_compose(&f, &cfg, rgb);
	printf("state %s %08x\n", name, cfg.state);
	hex_line("frame", name, rgb, sizeof rgb);
}

/* a table of the sprite block at `list`, `n` sprites, `npal` palettes,
 * over bg_color only */
static struct mst_desc spr_desc(uint32_t list, unsigned n, unsigned npal)
{
	struct mst_desc d;
	memset(&d, 0, sizeof d);
	d.flags = MST_FLAG_ENABLE;
	d.bg_color = 0x405060;
	d.spr_list = list;
	d.spr_count = n;
	d.spr_npal = npal;
	return d;
}

static void sprite_frames(void)
{
	struct mst_sprite s[MST_SPR_MAX];
	struct mst_desc d;

	for (size_t i = 0; i < sizeof s_src; i++)
		s_src[i] = (uint8_t)next();
	/* the palettes: random entries, the premultiplied one (palette 1)
	 * with each colour at most its alpha */
	for (size_t i = MST_SPR_PAL_OFF; i < sizeof s_block; i++)
		s_block[i] = (uint8_t)next();
	for (unsigned e = 0; e < 256; e++) {
		uint8_t *p = s_block + MST_SPR_PAL_OFF + MST_SPR_PAL_SIZE + 4 * e;
		for (int c = 0; c < 3; c++)
			p[c] = (uint8_t)(p[c] * p[3] / 255);
	}
	for (size_t i = 0; i < sizeof s_ui; i += 4) {
		/* premultiplied UI: some opaque, some clear, some between */
		uint8_t a = (uint8_t)(i % 12 == 0 ? 255 : i % 12 == 4 ? 0 : next());
		s_ui[i + 3] = a;
		for (int c = 0; c < 3; c++)
			s_ui[i + c] = (uint8_t)((next() & 255) * a / 255);
	}
	for (int k = 0; k < 3; k++)
		for (size_t i = 0; i < sizeof s_v[k]; i++)
			s_v[k][i] = (uint8_t)next();
	hex_line("mem", "sources", s_src, sizeof s_src);
	hex_line("mem", "palettes", s_block + MST_SPR_PAL_OFF, sizeof s_block - MST_SPR_PAL_OFF);
	hex_line("mem", "ui", s_ui, sizeof s_ui);
	hex_line("mem", "video_y", s_v[0], sizeof s_v[0]);
	hex_line("mem", "video_u", s_v[1], sizeof s_v[1]);
	hex_line("mem", "video_v", s_v[2], sizeof s_v[2]);

	/* every format, nearest: one sprite each, scaled up, on two bands
	 * (palettes 0 and 1 for the palettized ones), listed by dst_x */
	d = spr_desc(SPR_BLOCK, 8, 2);
	for (unsigned i = 0; i < 4; i++) {
		s[2 * i] = spr_at(i, 1 + 7 * i, 1, 6, 5, 0x100 * i);
		s[2 * i + 1] = spr_at(i + 4, 1 + 7 * i, 6, 6, 5, 0x100 * (i + 4));
	}
	s[7].pal = 1;   /* PAL8 premultiplied (fmt 7) */
	spr_frame("s_nearest", &d, s, 8);
	/* the same at 1:1 and whole positions, bilinear, then nearest: the
	 * same picture */
	for (unsigned i = 0; i < 8; i++) {
		s[i].bilinear = 1;
		s[i].step_x = s[i].step_y = 0x10000;
		s[i].offs_x = 0x10000; s[i].offs_y = 0;
	}
	spr_frame("s_bl_whole", &d, s, 8);
	for (unsigned i = 0; i < 8; i++)
		s[i].bilinear = 0;
	spr_frame("s_nr_whole", &d, s, 8);
	/* bilinear at fractions and scales, red and blue swapped, opacity */
	for (unsigned i = 0; i < 8; i++) {
		s[i].bilinear = 1;
		mst_scale_centered(s[i].src_w, s[i].dst_w, &s[i].step_x, &s[i].offs_x);
		mst_scale_centered(s[i].src_h, s[i].dst_h, &s[i].step_y, &s[i].offs_y);
		s[i].offs_x += 0x2C00 * (int32_t)i;
		s[i].swap_rb = i & 1;
		s[i].opacity = 255 - 30 * i;
	}
	spr_frame("s_bilinear", &d, s, 8);
	/* shrunk 3x vertically, a position left of the source */
	for (unsigned i = 0; i < 8; i++) {
		s[i].step_y = 0x30000;
		s[i].offs_x = -0x18000;
		s[i].dst_h = 2;
	}
	spr_frame("s_shrunk", &d, s, 8);

	/* the walker: ten sprites on one band, the first eight drawn; sprite
	 * 3 starts inside sprite 2 and cuts it; sprites 5 and 6 start at the
	 * same x (6 a pixel later) */
	d = spr_desc(SPR_BLOCK, 10, 1);
	for (unsigned i = 0; i < 10; i++)
		s[i] = spr_at(MST_FMT_ARGB4444, 3 * i, 2, 3, 6, 0x40 * i);
	s[2].dst_w = 5;
	s[6].dst_x = s[5].dst_x;
	spr_frame("s_walker", &d, s, 10);

	/* the four layers: the background (the UI's picture, opaque, a
	 * fraction in, bilinear), the video, the sprites, the UI
	 * premultiplied; then with VIDEO_ABOVE_UI */
	d = spr_desc(SPR_BLOCK, 3, 2);
	d.bg.enable = 1; d.bg.fmt = MST_FMT_XRGB8888; d.bg.opacity = 255; d.bg.bilinear = 1;
	d.bg.base = S_UI; d.bg.stride = S_OUT_W * 4; d.bg.src_w = S_OUT_W; d.bg.src_h = S_OUT_H;
	d.bg.dst_w = S_OUT_W; d.bg.dst_h = S_OUT_H; d.bg.step_x = d.bg.step_y = 0x10000;
	d.bg.offs_x = 0x6000;
	d.video.enable = 1; d.video.opacity = 200;
	d.video.base_y = S_VY; d.video.base_u = S_VU; d.video.base_v = S_VV;
	d.video.stride_y = 16; d.video.stride_c = 8; d.video.src_w = 16; d.video.src_h = 12;
	d.video.dst_x = 4; d.video.dst_y = 2; d.video.dst_w = 20; d.video.dst_h = 8;
	mst_scale_centered(16, 20, &d.video.step_x, &d.video.offs_x);
	mst_scale_centered(12, 8, &d.video.step_y, &d.video.offs_y);
	d.video.cstep_x = d.video.step_x / 2; d.video.coffs_x = d.video.offs_x / 2;
	d.video.cstep_y = d.video.step_y / 2; d.video.coffs_y = d.video.offs_y / 2 - 16384;
	d.video.csc = mst_csc_bt601_limited;
	d.ui.enable = 1; d.ui.fmt = MST_FMT_PARGB8888; d.ui.opacity = 255;
	d.ui.base = S_UI; d.ui.stride = S_OUT_W * 4; d.ui.src_w = S_OUT_W; d.ui.src_h = S_OUT_H;
	d.ui.dst_w = S_OUT_W; d.ui.dst_h = S_OUT_H; d.ui.step_x = d.ui.step_y = 0x10000;
	d.ui.offs_x = d.ui.offs_y = 0x8000;
	s[0] = spr_at(MST_FMT_PPAL8, 2, 1, 10, 9, 0x600);
	s[0].pal = 1;
	s[1] = spr_at(MST_FMT_ARGB8888, 10, 3, 9, 6, 0x200);
	s[2] = spr_at(MST_FMT_ARGB4444, 18, 0, 12, 12, 0x500);
	s[2].bilinear = 1;
	spr_frame("s_layers", &d, s, 3);
	d.flags |= MST_FLAG_VIDEO_ABOVE_UI;
	spr_frame("s_video_above", &d, s, 3);

	/* the rules: below the regions, a row of 1,200 bytes, a palette not
	 * loaded, an odd stride (7 bytes more for the row cache), a 1,017
	 * byte PAL8 row with an odd stride (fits) and one of 1,018 (does
	 * not), a disabled one: state bit 14, the others drawn */
	d = spr_desc(SPR_BLOCK, 8, 1);
	for (unsigned i = 0; i < 8; i++)
		s[i] = spr_at(MST_FMT_PAL8, 4 * i, 3, 4, 4, 0x20 * i);
	s[0].base = MST_BUF0_ADDR - 0x100;
	s[1].fmt = MST_FMT_ARGB8888; s[1].src_w = 300; s[1].stride = 1200;
	s[2].pal = 1;
	s[3].fmt = MST_FMT_ARGB4444; s[3].stride = 13;
	s[4].src_w = 1017; s[4].stride = 1017; s[4].src_h = 1;
	s[5].src_w = 1018; s[5].stride = 1018; s[5].src_h = 1;
	s[6].enable = 0;
	spr_frame("s_rules", &d, s, 8);
	/* a block past the regions' end: no sprite layer, state bit 13 */
	d = spr_desc(0x3FFFF000, 2, 4);
	spr_frame("s_block_out", &d, s + 6, 2);
	/* a count over 64 is 64, palettes over 4 are 4, the list's low bits
	 * ignored (the 64 sprites from the block, disabled between) */
	memset(s, 0, sizeof s);
	s[0] = spr_at(MST_FMT_PAL8, 3, 3, 9, 7, 0x80);
	s[0].pal = 3;
	s[63] = spr_at(MST_FMT_RGB565, 20, 2, 7, 7, 0x300);
	d = spr_desc(SPR_BLOCK | 5, 0x7F, 7);
	spr_frame("s_many", &d, s, 64);
	/* no sprite: the frame of 1.5 (the reserved words zero) */
	d = spr_desc(0, 0, 0);
	spr_frame("s_none", &d, s, 0);
}

/* 1.7: layer 2, the background's twin right over it. A cross-fade: an
 * 8x5 XRGB8888 picture in the background fading out, another in layer 2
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
	pic.base = SPR_SRC + 0x100; pic.stride = 8 * 4; pic.src_w = 8; pic.src_h = 5;
	pic.dst_w = S_OUT_W; pic.dst_h = S_OUT_H;
	mst_scale_centered(8, S_OUT_W, &pic.step_x, &pic.offs_x);
	mst_scale_centered(5, S_OUT_H, &pic.step_y, &pic.offs_y);

	d = spr_desc(0, 0, 0);
	d.flags |= MST_FLAG_LAYER2;
	d.bg = pic; d.bg.opacity = 0x77;
	d.layer2 = pic; d.layer2.base = SPR_SRC + 0x400; d.layer2.opacity = 0x87;
	d.layer2.dst_x = 3; d.layer2.dst_w = S_OUT_W - 3;
	spr_frame("l2_fade", &d, NULL, 0);

	d.ui.enable = 1; d.ui.fmt = MST_FMT_PARGB8888; d.ui.opacity = 255;
	d.ui.base = S_UI; d.ui.stride = S_OUT_W * 4; d.ui.src_w = S_OUT_W; d.ui.src_h = S_OUT_H;
	d.ui.dst_w = S_OUT_W; d.ui.dst_h = S_OUT_H; d.ui.step_x = d.ui.step_y = 0x10000;
	d.ui.offs_x = d.ui.offs_y = 0x8000;
	d.video.enable = 1; d.video.opacity = 200;
	d.video.base_y = S_VY; d.video.base_u = S_VU; d.video.base_v = S_VV;
	d.video.stride_y = 16; d.video.stride_c = 8; d.video.src_w = 16; d.video.src_h = 12;
	d.video.dst_x = 4; d.video.dst_y = 2; d.video.dst_w = 20; d.video.dst_h = 8;
	mst_scale_centered(16, 20, &d.video.step_x, &d.video.offs_x);
	mst_scale_centered(12, 8, &d.video.step_y, &d.video.offs_y);
	d.video.cstep_x = d.video.step_x / 2; d.video.coffs_x = d.video.offs_x / 2;
	d.video.cstep_y = d.video.step_y / 2; d.video.coffs_y = d.video.offs_y / 2 - 16384;
	d.video.csc = mst_csc_bt601_limited;
	spr_frame("l2_under", &d, NULL, 0);

	d.flags |= MST_FLAG_VIDEO_ABOVE_UI;
	d.bg.base = SPR_SRC + 0x400; d.bg.opacity = 255;
	d.layer2.base = SPR_SRC + 0x100; d.layer2.opacity = 0x40;
	d.layer2.fmt = MST_FMT_PARGB8888; d.layer2.swap_rb = 1;
	d.layer2.dst_x = 0; d.layer2.dst_w = S_OUT_W - 2;
	d.layer2.offs_x = pic.offs_x + 2 * (int32_t)pic.step_x;
	spr_frame("l2_swapped", &d, NULL, 0);

	d.flags &= ~(MST_FLAG_VIDEO_ABOVE_UI | MST_FLAG_LAYER2);
	spr_frame("l2_noflag", &d, NULL, 0);

	d.flags |= MST_FLAG_LAYER2;
	d.layer2.base = 0x21000000u;
	spr_frame("l2_out", &d, NULL, 0);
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
	sprite_frames();
	layer2_frames();
	return 0;
}
