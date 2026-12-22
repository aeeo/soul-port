/* soul-port 的 C 边界。
 *
 * libproc 的 socket_fdinfo 里带 C union（soi_proto.pri_tcp），Swift 不能安全表达；
 * 解码放在这里，Swift 只拿扁平结构。纯解码函数只吃缓冲区，便于用夹具单测。
 */
#ifndef SOUL_PORT_SYS_H
#define SOUL_PORT_SYS_H

#include <stddef.h>
#include <stdint.h>
#include <sys/types.h>

#ifdef __cplusplus
extern "C" {
#endif

#define SOUL_PORT_ADDR_MAX 64

typedef struct {
    int32_t  pid;                  /* 进程 pid */
    uint16_t port;                 /* 本机端口，host byte order */
    uint8_t  family;               /* 4 | 6 */
    uint8_t  state;                /* TSI_S_LISTEN */
    uint64_t handle;               /* soi_pcb，仅日志用，不参与判定 */
    uint32_t uid;                  /* 进程 owner uid */
    char     address[SOUL_PORT_ADDR_MAX]; /* 127.0.0.1 / 0.0.0.0 / ::1 / :: */
} soul_listener;

/* 纯解码：喂夹具可单测。返回条数，负值为 errno（-EINVAL）。 */
int soul_port_decode_fdlist(const void *buf, size_t len, int32_t *fds, int cap);
/* 1 = TCP 监听；0 = 非 TCP 监听；负值 = 缓冲区长度不符。 */
int soul_port_decode_socketinfo(const void *buf, size_t len, int32_t pid, soul_listener *out);
/* 返回 argc，命令行写入 out；负值为 errno。 */
int soul_port_parse_args(const void *buf, size_t len, char *out, size_t cap);
/* 返回 0，cwd 写入 out；负值为 errno。 */
int soul_port_parse_cwd(const void *buf, size_t len, char *out, size_t cap);

/* 取数：内部调 libproc，失败返回负 errno，不猜。 */
/* 全机扫描，返回监听条数；读不到 fd 表的 pid 数写入 unreadable_pids（可空）。 */
int soul_port_scan_listeners(soul_listener *out, int cap, int *unreadable_pids);
int soul_port_pid_args(int32_t pid, char *out, size_t cap);
int soul_port_pid_cwd(int32_t pid, char *out, size_t cap);
int soul_port_pid_path(int32_t pid, char *out, size_t cap);
int soul_port_pid_name(int32_t pid, char *out, size_t cap);
int soul_port_pid_uid(int32_t pid, uid_t *out);

/* 原始缓冲区，仅供 --dump-fixtures 生成测试夹具。负值为 errno。 */
ssize_t soul_port_raw_fdlist(int32_t pid, void *buf, size_t cap);
ssize_t soul_port_raw_socketinfo(int32_t pid, int32_t fd, void *buf, size_t cap);
ssize_t soul_port_raw_procargs(int32_t pid, void *buf, size_t cap);

#ifdef __cplusplus
}
#endif
#endif /* SOUL_PORT_SYS_H */