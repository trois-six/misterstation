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
 * (sws_getCachedContext) and the resampler are created once and reused.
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
	int sws_flags;
	SwrContext* swr;
	int out_rate;
	int flushing;
	int vdone;
	int adone;
} ms_video;

enum {
	MS_EOF = 0,
	MS_VIDEO = 1,
	MS_AUDIO = 2,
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
	swr_free(&v->swr);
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
	AVChannelLayout stereo = AV_CHANNEL_LAYOUT_STEREO;
	AVChannelLayout in_layout;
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

static int64_t to_us(int64_t ts, AVStream* st)
{
	if (ts == AV_NOPTS_VALUE)
		return -1;
	if (st->start_time != AV_NOPTS_VALUE)
		ts -= st->start_time;
	return av_rescale_q(ts, st->time_base, AV_TIME_BASE_Q);
}

/* Decodes until a video frame (MS_VIDEO) or an audio frame (MS_AUDIO) is
 * ready, or the end of the file (MS_EOF), or an error (< 0). *pts_us and
 * *duration_us get the frame's presentation time and duration (-1 / 0 when
 * unknown). */
int ms_video_next(ms_video* v, int64_t* pts_us, int64_t* duration_us)
{
	for (;;) {
		if (!v->vdone) {
			int r = avcodec_receive_frame(v->vdec, v->vframe);
			if (r == 0) {
				AVStream* st = v->fmt->streams[v->vidx];
				*pts_us = to_us(v->vframe->best_effort_timestamp, st);
				*duration_us = v->vframe->duration > 0
				    ? av_rescale_q(v->vframe->duration, st->time_base, AV_TIME_BASE_Q)
				    : 0;
				return MS_VIDEO;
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
				*pts_us = to_us(v->aframe->best_effort_timestamp, st);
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
		if (v->flushing)
			continue;

		int r = av_read_frame(v->fmt, v->pkt);
		if (r < 0) {
			/* End of file (or a read error): drain the decoders. */
			v->flushing = 1;
			avcodec_send_packet(v->vdec, NULL);
			if (v->adec)
				avcodec_send_packet(v->adec, NULL);
			continue;
		}
		if (v->pkt->stream_index == v->vidx)
			avcodec_send_packet(v->vdec, v->pkt);
		else if (v->adec && v->pkt->stream_index == v->aidx)
			avcodec_send_packet(v->adec, v->pkt);
		av_packet_unref(v->pkt);
	}
}

/* Scales and converts the last video frame to RGBA bytes, or with argb to
 * native-endian 0xAARRGGBB texels (AV_PIX_FMT_RGB32, the renderer's
 * texels: no reordering on upload), out_w x out_h, into dst (stride bytes
 * per row). Returns 0 on success. */
int ms_video_convert(ms_video* v, uint8_t* dst, int stride, int out_w, int out_h, int argb)
{
	AVFrame* f = v->vframe;
	v->sws = sws_getCachedContext(v->sws, f->width, f->height, f->format, out_w, out_h,
	                              argb ? AV_PIX_FMT_RGB32 : AV_PIX_FMT_RGBA, v->sws_flags,
	                              NULL, NULL, NULL);
	if (!v->sws)
		return -1;
	uint8_t* planes[4] = { dst, NULL, NULL, NULL };
	int strides[4] = { stride, 0, 0, 0 };
	int h = sws_scale(v->sws, (const uint8_t* const*)f->data, f->linesize, 0, f->height, planes,
	                  strides);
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
