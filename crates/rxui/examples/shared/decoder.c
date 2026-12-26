// Decodes a video with VA-API and gives the pictures to another program, without a copy.
//
//   cc -O2 -o decoder decoder.c -lavcodec -lavutil -lva
//   decoder FILE [--device PATH] [--copy | --bt601] [--linear] [--sync] [--lent N]
//
// FILE is H.264 or HEVC without a container, for example from
// `ffmpeg -i in.mp4 -c copy -bsf:v h264_mp4toannexb out.h264`. It starts again at its end.
//
// Standard input is a socket for packets, as `decoder.rs` makes it. Each packet is a `struct message`.
// Files come with it: those of a new buffer, one for each plane, or the memory for a copy. The other
// side answers with the number of a buffer when nobody reads it any more.
#define _GNU_SOURCE
#include <fcntl.h>
#include <libavcodec/avcodec.h>
#include <libavutil/hwcontext.h>
#include <libavutil/hwcontext_vaapi.h>
#include <poll.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>
#include <va/va_drmcommon.h>
#include <va/va_vpp.h>

enum { BUFFER = 1, PICTURE = 2, MEMORY = 3, PIXELS = 4 };
struct message {
    uint32_t kind, index, width, height, format, planes;
    uint64_t modifier;
    uint32_t offsets[4], strides[4];
    uint32_t matrix, is_full_range;
};
// Pictures that the other side can have at a time, at most.
#define LENT 8
static int most_lent = 4;
#define MOST 64

struct slot {
    VASurfaceID surface;
    AVFrame *frame; // Kept until the other side returns the buffer.
    void *pixels;   // For copies.
};
static struct slot slots[MOST];
static int used, lent, waits, pictures;

#define CHECK(ok, ...) do { if (!(ok)) { fprintf(stderr, "decoder: " __VA_ARGS__); fputc('\n', stderr); exit(1); } } while (0)

static void give(const struct message *m, const int *files, int count) {
    struct iovec data = {(void *)m, sizeof *m};
    char control[CMSG_SPACE(sizeof(int) * 4)] = {0};
    struct msghdr header = {.msg_iov = &data, .msg_iovlen = 1};
    if (count) {
        header.msg_control = control;
        header.msg_controller = CMSG_SPACE(sizeof(int) * count);
        struct cmsghdr *c = CMSG_FIRSTHDR(&header);
        c->cmsg_level = SOL_SOCKET;
        c->cmsg_type = SCM_RIGHTS;
        c->cmsg_len = CMSG_LEN(sizeof(int) * count);
        memcpy(CMSG_DATA(c), files, sizeof(int) * count);
    }
    if (sendmsg(0, &header, MSG_NOSIGNAL) < 0) {
        fprintf(stderr, "decoder: %d pictures in %d buffers, %d waits for a buffer\n", pictures, used, waits);
        exit(0);
    }
}
// Takes the buffers that came back. Waits for one if the other side has as many as it may.
static void take(void) {
    int waited = 0;
    for (;;) {
        uint32_t index;
        int must = lent >= most_lent;
        ssize_t got = recv(0, &index, sizeof index, must ? 0 : MSG_DONTWAIT);
        if (got == 0) exit(0);
        if (got < 0) break;
        waits += must && !waited++;
        av_frame_free(&slots[index].frame);
        lent--;
    }
}

int main(int argc, char **argv) {
    const char *device = "/dev/dri/renderD128", *path = argc > 1 ? argv[1] : "";
    int copy = 0, bt601 = 0, linear = 0, sync = 0;
    for (int i = 2; i < argc; i++) {
        if (!strcmp(argv[i], "--device") && i + 1 < argc) device = argv[++i];
        if (!strcmp(argv[i], "--lent") && i + 1 < argc) most_lent = atoi(argv[++i]);
        copy |= !strcmp(argv[i], "--copy");
        bt601 |= !strcmp(argv[i], "--bt601");
        linear |= !strcmp(argv[i], "--linear");
        sync |= !strcmp(argv[i], "--sync");
    }
    CHECK(most_lent > 0 && most_lent <= LENT, "--lent needs 1 to 8");
    FILE *file = fopen(path, "rb");
    CHECK(file, "cannot open %s", path);
    fseek(file, 0, SEEK_END);
    size_t size = ftell(file);
    rewind(file);
    uint8_t *data = calloc(1, size + AV_INPUT_BUFFER_PADDING_SIZE);
    CHECK(fread(data, 1, size, file) == size, "cannot read %s", path);

    AVBufferRef *hardware = NULL;
    CHECK(av_hwdevice_ctx_create(&hardware, AV_HWDEVICE_TYPE_VAAPI, device, NULL, 0) >= 0, "no VA-API on %s", device);
    VADisplay display = ((AVVAAPIDeviceContext *)((AVHWDeviceContext *)hardware->data)->hwctx)->display;
    int is_hevc = strstr(path, "265") || strstr(path, "hevc");
    enum AVCodecID id = is_hevc ? AV_CODEC_ID_HEVC : AV_CODEC_ID_H264;
    AVCodecContext *context = avcodec_alloc_context3(avcodec_find_decoder(id));
    context->hw_device_ctx = av_buffer_ref(hardware);
    context->extra_hw_frames = LENT + 2;
    enum AVPixelFormat choose(AVCodecContext *c, const enum AVPixelFormat *all) {
        (void)c;
        for (; *all != AV_PIX_FMT_NONE; all++)
            if (*all == AV_PIX_FMT_VAAPI) return *all;
        CHECK(0, "the hardware does not decode this video");
        return AV_PIX_FMT_NONE;
    }
    context->get_format = choose;
    CHECK(avcodec_open2(context, NULL, NULL) >= 0, "no decoder");
    AVCodecParserContext *parser = av_parser_init(id);

    // Surfaces for the video processor, if the pictures have to change.
    VAContextID processor = VA_INVALID_ID;
    VASurfaceID changed[LENT + 2];
    int is_changing = !copy && (bt601 || linear);

    AVPacket *packet = av_packet_alloc();
    AVFrame *frame = av_frame_alloc();
    struct timespec start;
    clock_gettime(CLOCK_MONOTONIC, &start);
    for (size_t at = 0;;) {
        if (at >= size) at = 0;
        at += av_parser_parse2(parser, context, &packet->data, &packet->size, data + at, size - at, AV_NOPTS_VALUE, AV_NOPTS_VALUE, 0);
        if (!packet->size) continue;
        CHECK(avcodec_send_packet(context, packet) >= 0, "a packet failed");
        while (avcodec_receive_frame(context, frame) >= 0) {
            take();
            struct message m = {.width = context->width, .height = context->height};
            int is_bt709 = frame->colorspace == AVCOL_SPC_BT709 || (frame->colorspace == AVCOL_SPC_UNSPECIFIED && m.height >= 720);
            m.matrix = is_bt709 && !(is_changing && bt601) ? 709 : 601;
            m.is_full_range = frame->color_range == AVCOL_RANGE_JPEG;
            VASurfaceID surface = (VASurfaceID)(uintptr_t)frame->data[3];
            if (is_changing) {
                if (processor == VA_INVALID_ID) {
                    VAConfigID config;
                    CHECK(!vaCreateConfig(display, VAProfileNone, VAEntrypointVideoProc, NULL, 0, &config), "no video processor");
                    uint64_t rows = 0;
                    VADRMFormatModifierList modifiers = {1, &rows};
                    VASurfaceAttrib attributes[2] = {
                        {VASurfaceAttribPixelFormat, VA_SURFACE_ATTRIB_SETTABLE, {VAGenericValueTypeInteger, {.i = VA_FOURCC_NV12}}},
                        {VASurfaceAttribDRMFormatModifiers, VA_SURFACE_ATTRIB_SETTABLE, {VAGenericValueTypePointer, {.p = &modifiers}}},
                    };
                    CHECK(!vaCreateSurfaces(display, VA_RT_FORMAT_YUV420, m.width, m.height, changed, LENT + 2, attributes, 1 + linear), "no surfaces");
                    CHECK(!vaCreateContext(display, config, m.width, m.height, 0, changed, LENT + 2, &processor), "no video processor");
                }
                VASurfaceID to = VA_INVALID_ID;
                for (int i = 0; i < LENT + 2 && to == VA_INVALID_ID; i++) {
                    to = changed[i];
                    for (int s = 0; s < used; s++)
                        if (slots[s].surface == changed[i] && slots[s].frame) to = VA_INVALID_ID;
                }
                VARectangle all = {0, 0, m.width, m.height};
                VAProcPipelineParameterBuffer parameters = {
                    .surface = surface, .surface_region = &all, .output_region = &all,
                    .surface_color_standard = is_bt709 ? VAProcColorStandardBT709 : VAProcColorStandardBT601,
                    .output_color_standard = m.matrix == 709 ? VAProcColorStandardBT709 : VAProcColorStandardBT601,
                };
                VABufferID buffer;
                CHECK(!vaCreateBuffer(display, processor, VAProcPipelineParameterBufferType, sizeof parameters, 1, &parameters, &buffer), "no memory");
                CHECK(!vaBeginPicture(display, processor, to) && !vaRenderPicture(display, processor, &buffer, 1) && !vaEndPicture(display, processor), "the video processor failed");
                vaDestroyBuffer(display, buffer);
                surface = to;
            }
            int index = 0;
            if (copy) {
                while (index < used && slots[index].frame) index++;
            } else {
                while (index < used && slots[index].surface != surface) index++;
            }
            m.index = index;
            if (index == used) {
                CHECK(used < MOST, "too many buffers");
                used++;
                slots[index].surface = surface;
                int files[4], count = 0;
                if (copy) {
                    size_t bytes = m.width * m.height / 2 * 3;
                    files[count++] = memfd_create("decoder", MFD_CLOEXEC);
                    CHECK(ftruncate(files[0], bytes) == 0, "no memory");
                    slots[index].pixels = mmap(NULL, bytes, PROT_READ | PROT_WRITE, MAP_SHARED, files[0], 0);
                    m.kind = MEMORY;
                } else {
                    VADRMPRIMESurfaceDescriptor d;
                    CHECK(!vaExportSurfaceHandle(display, surface, VA_SURFACE_ATTRIB_MEM_TYPE_DRM_PRIME_2, VA_EXPORT_SURFACE_READ_ONLY | VA_EXPORT_SURFACE_COMPOSED_LAYERS, &d)
                          || !vaExportSurfaceHandle(display, surface, VA_SURFACE_ATTRIB_MEM_TYPE_DRM_PRIME_2, VA_EXPORT_SURFACE_READ_ONLY | VA_EXPORT_SURFACE_SEPARATE_LAYERS, &d), "cannot export a picture");
                    m.kind = BUFFER;
                    m.format = d.fourcc;
                    m.modifier = d.objects[0].drm_format_modifier;
                    for (unsigned l = 0; l < d.num_layers; l++)
                        for (unsigned p = 0; p < d.layers[l].num_planes; p++, count++) {
                            files[count] = d.objects[d.layers[l].object_index[p]].fd;
                            m.offsets[count] = d.layers[l].offset[p];
                            m.strides[count] = d.layers[l].pitch[p];
                        }
                    m.planes = count;
                    fprintf(stderr, "decoder: buffer %d, %ux%u, %.4s, modifier %#lx, %d planes in %u objects\n", index, m.width, m.height, (char *)&m.format, (unsigned long)m.modifier, count, d.num_objects);
                }
                give(&m, files, count);
                // Planes can share a file.
                for (int i = 0; i < count; i++) {
                    int is_first = 1;
                    for (int j = 0; j < i; j++) is_first &= files[j] != files[i];
                    if (is_first) close(files[i]);
                }
            }
            if (copy) {
                AVFrame *to = av_frame_alloc();
                size_t luma = m.width * m.height;
                void keep(void *o, uint8_t *d) { (void)o; (void)d; }
                *to = (AVFrame){0};
                av_frame_unref(to);
                to->format = AV_PIX_FMT_NV12;
                to->width = m.width;
                to->height = m.height;
                to->data[0] = slots[index].pixels;
                to->data[1] = to->data[0] + luma;
                to->linesize[0] = to->linesize[1] = m.width;
                to->buf[0] = av_buffer_create(to->data[0], luma / 2 * 3, keep, NULL, 0);
                CHECK(av_hwframe_transfer_data(to, frame, 0) >= 0, "cannot read a picture");
                av_frame_free(&to);
            } else if (sync) {
                vaSyncSurface(display, surface);
            }
            slots[index].frame = av_frame_clone(frame);
            av_frame_unref(frame);
            lent++;

            long long next = start.tv_nsec + pictures * 1000000000LL / 60;
            struct timespec until = {start.tv_sec + next / 1000000000LL, next % 1000000000LL};
            clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &until, NULL);
            pictures++;
            m.kind = copy ? PIXELS : PICTURE;
            give(&m, NULL, 0);
        }
    }
}
