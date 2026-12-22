/*
 * A small, stable C interface over FFmpeg for the FFmpeg video player
 * (src/core/video/ffmpeg_sys.rs declares it on the Rust side).
 *
 * All FFmpeg structures are only touched here, so the Rust code does not
 * depend on their layout, which changes between FFmpeg major versions:
 * the shim compiles against whichever FFmpeg headers the build finds (the
 * system's on a PC, the static build of scripts/build-ffmpeg.sh for the
 * DE10-Nano and the Raspberry Pi).
 *
 * Nothing is allocated per frame: the packet, the two frames, the scaler
 * (sws_getCachedContext), the resampler and the queue of video packets
 * are created once and reused (a queued packet keeps the demuxer's
 * reference to its data: av_packet_move_ref copies no bytes).
 */
#include <stdint.h>
#include <string.h>

#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/avutil.h>
#include <libavutil/channel_layout.h>
#include <libavutil/opt.h>
#include <libswresample/swresample.h>
#include <libswscale/swscale.h>

typedef struct ms_video_info {
	int width;
	int height;
	int has_audio;
	int64_t duration_us;
} ms_video_info;

/* Video packets read ahead while the picture queue is full, to decode the
 * sound ahead of the picture (2 s at 60 fps). */
#define MS_VQ_CAP 128

typedef struct ms_video {
	AVFormatContext* fmt;
	AVCodecContext* vdec;
	AVCodecContext* adec;
	int vidx;
	int aidx;
	AVPacket* pkt;
	AVFrame* vframe;
	AVFrame* aframe;
	struct SwsContext* sws;
	/* the scaler to 4:2:0 planes (MiSTer's FPGA compositor) */
	struct SwsContext* sws_yuv;
	/* a scaled conversion of 4:2:0 planes in two steps (ms_video_convert):
	 * the planes scaled into mid, then converted without scaling */
	struct SwsContext* sws_mid;
	struct SwsContext* sws_rgb;
	AVFrame* mid;
	int sws_flags;
	SwrContext* swr;
	int out_rate;
	int flushing;
	int vdone;
	int adone;
	/* video packets read ahead (a ring), and whether the video decoder
	 * still has to get the end-of-file flush after them */
	AVPacket* vq[MS_VQ_CAP];
	int vq_head;
	int vq_len;
	int vflush;
} ms_video;

enum {
	MS_EOF = 0,
	MS_VIDEO = 1,
	MS_AUDIO = 2,
	/* nothing more without decoding a picture (see ms_video_next) */
	MS_BLOCKED = 3,
};

static AVCodecContext* open_decoder(AVStream* st, int threads, int skip_loop_filter)
{
	const AVCodec* codec = avcodec_find_decoder(st->codecpar->codec_id);
	if (!codec)
		return NULL;
	AVCodecContext* c = avcodec_alloc_context3(codec);
	if (!c)
		return NULL;
	if (avcodec_parameters_to_context(c, st->codecpar) < 0) {
		avcodec_free_context(&c);
		return NULL;
	}
	c->pkt_timebase = st->time_base;
	c->thread_count = threads;
	if (skip_loop_filter)
		c->skip_loop_filter = AVDISCARD_ALL;
	if (avcodec_open2(c, codec, NULL) < 0) {
		avcodec_free_context(&c);
		return NULL;
	}
	return c;
}

void ms_video_close(ms_video* v)
{
	if (!v)
		return;
	sws_freeContext(v->sws);
	sws_freeContext(v->sws_yuv);
	sws_freeContext(v->sws_mid);
	sws_freeContext(v->sws_rgb);
	av_frame_free(&v->mid);
	swr_free(&v->swr);
	for (int i = 0; i < MS_VQ_CAP; i++)
		av_packet_free(&v->vq[i]);
	av_frame_free(&v->vframe);
	av_frame_free(&v->aframe);
	av_packet_free(&v->pkt);
	avcodec_free_context(&v->vdec);
	avcodec_free_context(&v->adec);
	avformat_close_input(&v->fmt);
	av_free(v);
}

/* Opens the file and its best video stream (the media parsing step).
 * Returns NULL when there is no decodable video stream. */
ms_video* ms_video_open(const char* path, int threads, int skip_loop_filter, int sws_flags,
                        ms_video_info* info)
{
	av_log_set_level(AV_LOG_QUIET);

	ms_video* v = av_mallocz(sizeof(*v));
	if (!v)
		return NULL;
	v->vidx = -1;
	v->aidx = -1;
	v->sws_flags = sws_flags;

	if (avformat_open_input(&v->fmt, path, NULL, NULL) < 0)
		goto fail;
	if (avformat_find_stream_info(v->fmt, NULL) < 0)
		goto fail;

	v->vidx = av_find_best_stream(v->fmt, AVMEDIA_TYPE_VIDEO, -1, -1, NULL, 0);
	if (v->vidx < 0)
		goto fail;
	v->aidx = av_find_best_stream(v->fmt, AVMEDIA_TYPE_AUDIO, -1, v->vidx, NULL, 0);

	for (unsigned i = 0; i < v->fmt->nb_streams; i++)
		if ((int)i != v->vidx)
			v->fmt->streams[i]->discard = AVDISCARD_ALL;

	v->vdec = open_decoder(v->fmt->streams[v->vidx], threads, skip_loop_filter);
	if (!v->vdec)
		goto fail;

	v->pkt = av_packet_alloc();
	v->vframe = av_frame_alloc();
	if (!v->pkt || !v->vframe)
		goto fail;

	info->width = v->vdec->width;
	info->height = v->vdec->height;
	info->has_audio = v->aidx >= 0;
	info->duration_us = v->fmt->duration;
	return v;

fail:
	ms_video_close(v);
	return NULL;
}

/* Opens the audio decoder and a resampler to interleaved stereo S16 at
 * out_rate. Returns 0 on success. */
int ms_video_enable_audio(ms_video* v, int out_rate)
{
	if (v->aidx < 0)
		return -1;
	AVStream* st = v->fmt->streams[v->aidx];
	v->adec = open_decoder(st, 1, 0);
	if (!v->adec)
		return -1;
	v->aframe = av_frame_alloc();
	if (!v->aframe)
		return -1;
	for (int i = 0; i < MS_VQ_CAP; i++) {
		v->vq[i] = av_packet_alloc();
		if (!v->vq[i])
			return -1;
	}
	AVChannelLayout stereo = AV_CHANNEL_LAYOUT_STEREO;
	/* zeroed: av_channel_layout_copy uninits its destination first, which
	 * frees the map of a stack layout whose garbage reads as a custom
	 * order (a SIGSEGV in free on the decoder thread, depending on what
	 * the stack held). */
	AVChannelLayout in_layout = { 0 };
	if (v->adec->ch_layout.order == AV_CHANNEL_ORDER_UNSPEC)
		av_channel_layout_default(&in_layout, v->adec->ch_layout.nb_channels);
	else if (av_channel_layout_copy(&in_layout, &v->adec->ch_layout) < 0)
		return -1;
	int r = swr_alloc_set_opts2(&v->swr, &stereo, AV_SAMPLE_FMT_S16, out_rate, &in_layout,
	                            v->adec->sample_fmt, v->adec->sample_rate, 0, NULL);
	av_channel_layout_uninit(&in_layout);
	if (r < 0 || swr_init(v->swr) < 0) {
		swr_free(&v->swr);
		return -1;
	}
	v->out_rate = out_rate;
	st->discard = AVDISCARD_DEFAULT;
	return 0;
}

/* A timestamp of st in microseconds from the start of the file, which is
 * common to its streams: from each stream's own start, an AAC track and
 * its encoder's priming (starting 21 ms before the picture) was heard that
 * much late. */
static int64_t to_us(const ms_video* v, int64_t ts, AVStream* st)
{
	if (ts == AV_NOPTS_VALUE)
		return -1;
	int64_t us = av_rescale_q(ts, st->time_base, AV_TIME_BASE_Q);
	if (v->fmt->start_time != AV_NOPTS_VALUE)
		us -= v->fmt->start_time;
	else if (st->start_time != AV_NOPTS_VALUE)
		us -= av_rescale_q(st->start_time, st->time_base, AV_TIME_BASE_Q);
	return us;
}

/* Decodes until a video frame (MS_VIDEO) or an audio frame (MS_AUDIO) is
 * ready, or the end of the file (MS_EOF), or an error (< 0). *pts_us and
 * *duration_us get the frame's presentation time and duration (-1 / 0 when
 * unknown).
 *
 * Without want_video, no picture is decoded: the file is read ahead for
 * its sound, the video packets queued for later, until the queue is full
 * or the file ends (MS_BLOCKED). */
int ms_video_next(ms_video* v, int64_t* pts_us, int64_t* duration_us, int want_video)
{
	for (;;) {
		if (want_video && !v->vdone) {
			int r = avcodec_receive_frame(v->vdec, v->vframe);
			if (r == 0) {
				AVStream* st = v->fmt->streams[v->vidx];
				*pts_us = to_us(v, v->vframe->best_effort_timestamp, st);
				*duration_us = v->vframe->duration > 0
				    ? av_rescale_q(v->vframe->duration, st->time_base, AV_TIME_BASE_Q)
				    : 0;
				return MS_VIDEO;
			}
			if (r == AVERROR(EAGAIN) && v->vq_len) {
				/* the packets read ahead first, in order */
				avcodec_send_packet(v->vdec, v->vq[v->vq_head]);
				av_packet_unref(v->vq[v->vq_head]);
				v->vq_head = (v->vq_head + 1) % MS_VQ_CAP;
				v->vq_len--;
				continue;
			}
			if (r == AVERROR(EAGAIN) && v->vflush) {
				avcodec_send_packet(v->vdec, NULL);
				v->vflush = 0;
				continue;
			}
			/* after the flush packet a decoder only drains then ends */
			if (r == AVERROR_EOF || (r == AVERROR(EAGAIN) && v->flushing))
				v->vdone = 1;
			else if (r != AVERROR(EAGAIN))
				return r;
		}
		if (v->adec && !v->adone) {
			int r = avcodec_receive_frame(v->adec, v->aframe);
			if (r == 0) {
				AVStream* st = v->fmt->streams[v->aidx];
				*pts_us = to_us(v, v->aframe->best_effort_timestamp, st);
				*duration_us = 0;
				return MS_AUDIO;
			}
			if (r == AVERROR_EOF || (r == AVERROR(EAGAIN) && v->flushing))
				v->adone = 1;
			else if (r != AVERROR(EAGAIN))
				return r;
		}
		if (v->vdone && (!v->adec || v->adone))
			return MS_EOF;
		if (!want_video && (!v->adec || v->flushing || v->vq_len == MS_VQ_CAP))
			return MS_BLOCKED;
		if (v->flushing)
			continue;

		int r = av_read_frame(v->fmt, v->pkt);
		if (r < 0) {
			/* End of file (or a read error): drain the decoders, the video
			 * one after the packets read ahead. */
			v->flushing = 1;
			v->vflush = 1;
			if (v->adec)
				avcodec_send_packet(v->adec, NULL);
			continue;
		}
		if (v->pkt->stream_index == v->vidx) {
			if (want_video && !v->vq_len) {
				avcodec_send_packet(v->vdec, v->pkt);
			} else {
				int tail = (v->vq_head + v->vq_len) % MS_VQ_CAP;
				av_packet_move_ref(v->vq[tail], v->pkt);
				v->vq_len++;
			}
		} else if (v->adec && v->pkt->stream_index == v->aidx) {
			avcodec_send_packet(v->adec, v->pkt);
		}
		av_packet_unref(v->pkt);
	}
}

/* The last video frame's 8-bit 4:2:0 planes scaled to out_w x out_h into
 * v->mid (same format: no range conversion). Returns 0 on success. */
static int scale_planes(ms_video* v, int out_w, int out_h)
{
	AVFrame* f = v->vframe;
	AVFrame* m = v->mid;
	if (!m || m->width != out_w || m->height != out_h || m->format != f->format) {
		av_frame_free(&v->mid);
		m = av_frame_alloc();
		if (!m)
			return -1;
		m->width = out_w;
		m->height = out_h;
		m->format = f->format;
		if (av_frame_get_buffer(m, 0) < 0) {
			av_frame_free(&m);
			return -1;
		}
		v->mid = m;
	}
	v->sws_mid = sws_getCachedContext(v->sws_mid, f->width, f->height, f->format, out_w, out_h,
	                                  f->format, v->sws_flags, NULL, NULL, NULL);
	if (!v->sws_mid)
		return -1;
	int h = sws_scale(v->sws_mid, (const uint8_t* const*)f->data, f->linesize, 0, f->height,
	                  m->data, m->linesize);
	return h == out_h ? 0 : -1;
}

/* Scales and converts the last video frame to RGBA bytes, or with argb to
 * native-endian 0xAARRGGBB texels (AV_PIX_FMT_RGB32, the renderer's
 * texels: no reordering on upload) with MS_CONVERT_ARGB in flags, out_w x
 * out_h, into dst (stride bytes per row). Returns 0 on success.
 *
 * 8-bit 4:2:0 planes of another size are scaled first (planar, as the
 * FPGA compositor's are), then converted at their new size: libswscale
 * scales and converts packed RGB in one pass in C, about three times the
 * time of the two passes on the DE10-Nano's Cortex-A9 (a 640x480 MPEG-2
 * picture to 467x368 ARGB: 26.6 ms in one pass); MS_CONVERT_ONE_PASS in
 * flags keeps the one pass (the benches' and the perf builds' comparison). */
enum {
	MS_CONVERT_ARGB = 1,
	MS_CONVERT_ONE_PASS = 2,
};

int ms_video_convert(ms_video* v, uint8_t* dst, int stride, int out_w, int out_h, int flags)
{
	AVFrame* f = v->vframe;
	int argb = flags & MS_CONVERT_ARGB;
	enum AVPixelFormat out = argb ? AV_PIX_FMT_RGB32 : AV_PIX_FMT_RGBA;
	uint8_t* planes[4] = { dst, NULL, NULL, NULL };
	int strides[4] = { stride, 0, 0, 0 };
	int planar = f->format == AV_PIX_FMT_YUV420P || f->format == AV_PIX_FMT_YUVJ420P;
	if (!(flags & MS_CONVERT_ONE_PASS) && planar && (out_w != f->width || out_h != f->height) &&
	    scale_planes(v, out_w, out_h) == 0) {
		v->sws_rgb = sws_getCachedContext(v->sws_rgb, out_w, out_h, f->format, out_w, out_h,
		                                  out, v->sws_flags, NULL, NULL, NULL);
		if (!v->sws_rgb)
			return -1;
		int h = sws_scale(v->sws_rgb, (const uint8_t* const*)v->mid->data, v->mid->linesize,
		                  0, out_h, planes, strides);
		return h == out_h ? 0 : -1;
	}
	v->sws = sws_getCachedContext(v->sws, f->width, f->height, f->format, out_w, out_h, out,
	                              v->sws_flags, NULL, NULL, NULL);
	if (!v->sws)
		return -1;
	int h = sws_scale(v->sws, (const uint8_t* const*)f->data, f->linesize, 0, f->height, planes,
	                  strides);
	return h == out_h ? 0 : -1;
}

/* The last video frame's planes, when they are 8-bit 4:2:0 (yuv420p or
 * yuvj420p, the formats MiSTer's FPGA compositor reads as they are):
 * planes and linesizes get Y, U, V; returns 1 for yuvj420p (full range, as
 * libswscale reads it), 0 for yuv420p, -1 for any other format. */
int ms_video_yuv420(ms_video* v, const uint8_t** planes, int* linesizes, int* w, int* h)
{
	AVFrame* f = v->vframe;
	if (f->format != AV_PIX_FMT_YUV420P && f->format != AV_PIX_FMT_YUVJ420P)
		return -1;
	for (int i = 0; i < 3; i++) {
		planes[i] = f->data[i];
		linesizes[i] = f->linesize[i];
	}
	*w = f->width;
	*h = f->height;
	return f->format == AV_PIX_FMT_YUVJ420P;
}

/* Scales and converts the last video frame to 8-bit 4:2:0 planes (yuv420p,
 * limited range: libswscale converts a full-range source), out_w x out_h,
 * into y (ys bytes per row), u and vv (cs bytes per row). Returns 0 on
 * success. */
int ms_video_convert_yuv420(ms_video* v, uint8_t* y, int ys, uint8_t* u, uint8_t* vv, int cs,
                            int out_w, int out_h)
{
	AVFrame* f = v->vframe;
	v->sws_yuv = sws_getCachedContext(v->sws_yuv, f->width, f->height, f->format, out_w, out_h,
	                                  AV_PIX_FMT_YUV420P, v->sws_flags, NULL, NULL, NULL);
	if (!v->sws_yuv)
		return -1;
	uint8_t* planes[4] = { y, u, vv, NULL };
	int strides[4] = { ys, cs, cs, 0 };
	int h = sws_scale(v->sws_yuv, (const uint8_t* const*)f->data, f->linesize, 0, f->height,
	                  planes, strides);
	return h == out_h ? 0 : -1;
}

/* Resamples the last audio frame into out (interleaved stereo S16), at most
 * capacity frames. Call again with no new frame (after it returned
 * capacity) to get what the resampler kept. Returns the number of frames
 * written, or < 0. */
int ms_video_audio(ms_video* v, int16_t* out, int capacity, int fresh)
{
	uint8_t* planes[1] = { (uint8_t*)out };
	if (fresh)
		return swr_convert(v->swr, planes, capacity, (const uint8_t**)v->aframe->extended_data,
		                   v->aframe->nb_samples);
	return swr_convert(v->swr, planes, capacity, NULL, 0);
}

/* Goes back to the beginning of the file (loop). Returns 0 on success. */
int ms_video_rewind(ms_video* v)
{
	int r = avformat_seek_file(v->fmt, -1, INT64_MIN, 0, 0, 0);
	if (r < 0)
		r = av_seek_frame(v->fmt, v->vidx, 0, AVSEEK_FLAG_BACKWARD);
	while (v->vq_len) {
		av_packet_unref(v->vq[v->vq_head]);
		v->vq_head = (v->vq_head + 1) % MS_VQ_CAP;
		v->vq_len--;
	}
	v->vq_head = 0;
	v->vflush = 0;
	avcodec_flush_buffers(v->vdec);
	if (v->adec)
		avcodec_flush_buffers(v->adec);
	if (v->swr) {
		/* drop what the resampler buffered */
		swr_init(v->swr);
	}
	v->flushing = 0;
	v->vdone = 0;
	v->adone = 0;
	return r < 0 ? r : 0;
}

/*
 * One audio decoder without a container, for the network music
 * (src/core/streaming/codec.rs, which cuts the packets itself: ADTS
 * frames, Ogg packets).
 */
typedef struct ms_audio {
	AVCodecContext* c;
	AVPacket* pkt;
	AVFrame* frame;
} ms_audio;

enum {
	MS_CODEC_AAC = 1,
	MS_CODEC_OPUS = 2,
};

void ms_audio_close(ms_audio* a)
{
	if (!a)
		return;
	avcodec_free_context(&a->c);
	av_packet_free(&a->pkt);
	av_frame_free(&a->frame);
	av_free(a);
}

/* NULL when the decoder is not built in or refuses its header. */
ms_audio* ms_audio_open(int codec, const uint8_t* extra, int extra_size)
{
	av_log_set_level(AV_LOG_QUIET);
	const AVCodec* dec =
	    avcodec_find_decoder(codec == MS_CODEC_AAC ? AV_CODEC_ID_AAC : AV_CODEC_ID_OPUS);
	if (!dec || extra_size < 0)
		return NULL;
	ms_audio* a = av_mallocz(sizeof(*a));
	if (!a)
		return NULL;
	a->c = avcodec_alloc_context3(dec);
	a->pkt = av_packet_alloc();
	a->frame = av_frame_alloc();
	if (!a->c || !a->pkt || !a->frame)
		goto fail;
	a->c->thread_count = 1;
	if (extra_size > 0) {
		a->c->extradata = av_mallocz((size_t)extra_size + AV_INPUT_BUFFER_PADDING_SIZE);
		if (!a->c->extradata)
			goto fail;
		memcpy(a->c->extradata, extra, (size_t)extra_size);
		a->c->extradata_size = extra_size;
	}
	if (codec == MS_CODEC_OPUS) {
		a->c->sample_rate = 48000;
		av_channel_layout_default(&a->c->ch_layout, 2);
	}
	if (avcodec_open2(a->c, dec, NULL) < 0)
		goto fail;
	return a;
fail:
	ms_audio_close(a);
	return NULL;
}

/* Gives one packet (copied). 0, or an FFmpeg error. */
int ms_audio_send(ms_audio* a, const uint8_t* data, int size)
{
	int r = av_new_packet(a->pkt, size);
	if (r < 0)
		return r;
	memcpy(a->pkt->data, data, (size_t)size);
	r = avcodec_send_packet(a->c, a->pkt);
	av_packet_unref(a->pkt);
	return r;
}

static int16_t clip_s16(float v)
{
	v *= 32767.0f;
	/* (a NaN fails both comparisons: silence) */
	if (v >= 32767.0f)
		return 32767;
	if (v > -32768.0f)
		return (int16_t)v;
	return v <= -32768.0f ? -32768 : 0;
}

/* The next decoded frame in stereo (mono doubled, the first two channels
 * kept) and its rate. The number of frames written, 0 when another packet
 * is needed, or a negative error. */
int ms_audio_receive(ms_audio* a, int16_t* out, int capacity, int* rate)
{
	int r = avcodec_receive_frame(a->c, a->frame);
	if (r == AVERROR(EAGAIN) || r == AVERROR_EOF)
		return 0;
	if (r < 0)
		return r;
	const AVFrame* f = a->frame;
	const int n = f->nb_samples;
	const int ch = f->ch_layout.nb_channels;
	r = AVERROR_INVALIDDATA;
	if (n >= 0 && n <= capacity && ch > 0) {
		const int right = ch > 1 ? 1 : 0;
		r = n;
		switch (f->format) {
		case AV_SAMPLE_FMT_FLTP: {
			const float* l = (const float*)f->extended_data[0];
			const float* rt = (const float*)f->extended_data[right];
			for (int i = 0; i < n; i++) {
				out[2 * i] = clip_s16(l[i]);
				out[2 * i + 1] = clip_s16(rt[i]);
			}
			break;
		}
		case AV_SAMPLE_FMT_FLT: {
			const float* s = (const float*)f->extended_data[0];
			for (int i = 0; i < n; i++) {
				out[2 * i] = clip_s16(s[i * ch]);
				out[2 * i + 1] = clip_s16(s[i * ch + right]);
			}
			break;
		}
		case AV_SAMPLE_FMT_S16P: {
			const int16_t* l = (const int16_t*)f->extended_data[0];
			const int16_t* rt = (const int16_t*)f->extended_data[right];
			for (int i = 0; i < n; i++) {
				out[2 * i] = l[i];
				out[2 * i + 1] = rt[i];
			}
			break;
		}
		default:
			r = AVERROR_INVALIDDATA;
		}
	}
	*rate = f->sample_rate;
	av_frame_unref(a->frame);
	return r;
}
