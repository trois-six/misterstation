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
	return 0;
}
