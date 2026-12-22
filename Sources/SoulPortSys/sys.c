/* libproc / sysctl 取数与纯解码实现。见 include/SoulPortSys.h 的边界说明。 */
#include "SoulPortSys.h"

#include <arpa/inet.h>
#include <errno.h>
#include <libproc.h>
#include <net/if.h>
#include <netinet/in.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/proc_info.h>
#include <sys/sysctl.h>

/* SDK 增删字段时在编译期就红，而不是运行时给错数。
 * 这几条断言锁的是我们实际依赖的偏移关系，不是整个内核 ABI。 */
_Static_assert(sizeof(struct proc_fdinfo) == 8, "proc_fdinfo 布局变了");
_Static_assert(sizeof(struct socket_fdinfo) == PROC_PIDFDSOCKETINFO_SIZE,
               "socket_fdinfo 与 SDK 常量不一致");
_Static_assert(offsetof(struct socket_fdinfo, psi) == sizeof(struct proc_fileinfo),
               "socket_fdinfo.psi 偏移变了");
_Static_assert(offsetof(struct tcp_sockinfo, tcpsi_state) == sizeof(struct in_sockinfo),
               "tcp_sockinfo.tcpsi_state 偏移变了");
_Static_assert(sizeof(struct in4in6_addr) == 16, "in4in6_addr 不是 16 字节");

static void copy_cstr(char *out, size_t cap, const char *src) {
    if (!out || cap == 0) return;
    if (!src) {
        out[0] = '\0';
        return;
    }
    size_t n = strnlen(src, cap - 1);
    memcpy(out, src, n);
    out[n] = '\0';
}

static void format_address(const struct in_sockinfo *ini, char *out, size_t cap) {
    if (!out || cap == 0) return;
    out[0] = '\0';
    if (ini->insi_vflag & INI_IPV4) {
        char tmp[INET_ADDRSTRLEN] = {0};
        if (inet_ntop(AF_INET, &ini->insi_laddr.ina_46.i46a_addr4, tmp, sizeof(tmp))) {
            copy_cstr(out, cap, tmp);
        }
        return;
    }
    char tmp[INET6_ADDRSTRLEN] = {0};
    if (!inet_ntop(AF_INET6, &ini->insi_laddr.ina_6, tmp, sizeof(tmp))) return;
    unsigned int ifindex = ini->insi_v6.in6_ifindex;
    int loopback = strcmp(tmp, "::1") == 0 || strcmp(tmp, "::") == 0;
    if (ifindex != 0 && !loopback) {
        char ifname[IF_NAMESIZE] = {0};
        if (if_indextoname(ifindex, ifname)) {
            snprintf(out, cap, "%s%%%s", tmp, ifname);
            return;
        }
    }
    copy_cstr(out, cap, tmp);
}

int soul_port_decode_fdlist(const void *buf, size_t len, int32_t *fds, int cap) {
    if (!buf || len % sizeof(struct proc_fdinfo) != 0) return -EINVAL;
    const struct proc_fdinfo *items = (const struct proc_fdinfo *)buf;
    size_t total = len / sizeof(*items);
    int count = 0;
    for (size_t i = 0; i < total; i++) {
        if (items[i].proc_fdtype != PROX_FDTYPE_SOCKET) continue;
        if (fds && count < cap) fds[count] = items[i].proc_fd;
        count++;
    }
    return count;
}

int soul_port_decode_socketinfo(const void *buf, size_t len, int32_t pid, soul_listener *out) {
    if (!buf || !out || len != sizeof(struct socket_fdinfo)) return -EINVAL;
    const struct socket_fdinfo *info = (const struct socket_fdinfo *)buf;
    if (info->psi.soi_kind != SOCKINFO_TCP) return 0;
    const struct tcp_sockinfo *tcp = &info->psi.soi_proto.pri_tcp;
    if (tcp->tcpsi_state != TSI_S_LISTEN) return 0;
    const struct in_sockinfo *ini = &tcp->tcpsi_ini;

    memset(out, 0, sizeof(*out));
    out->pid = pid;
    out->port = ntohs((uint16_t)ini->insi_lport);
    out->family = (ini->insi_vflag & INI_IPV4) ? 4 : 6;
    out->state = (uint8_t)tcp->tcpsi_state;
    out->handle = info->psi.soi_pcb;
    format_address(ini, out->address, sizeof(out->address));
    return 1;
}

int soul_port_parse_args(const void *buf, size_t len, char *out, size_t cap) {
    if (!buf || !out || cap == 0 || len < sizeof(int)) return -EINVAL;
    const char *p = (const char *)buf;
    const char *end = p + len;
    int argc = 0;
    memcpy(&argc, p, sizeof(argc));
    p += sizeof(argc);
    if (argc <= 0) return -EINVAL;

    /* 第一段是可执行文件路径，随后是若干 NUL 填充。 */
    while (p < end && *p != '\0') p++;
    while (p < end && *p == '\0') p++;

    size_t used = 0;
    out[0] = '\0';
    for (int i = 0; i < argc && p < end; i++) {
        size_t remain = (size_t)(end - p);
        size_t n = strnlen(p, remain);
        if (i > 0 && used + 1 < cap) {
            out[used++] = ' ';
            out[used] = '\0';
        }
        size_t room = used + 1 < cap ? cap - used - 1 : 0;
        size_t take = n < room ? n : room;
        if (take > 0) {
            memcpy(out + used, p, take);
            used += take;
            out[used] = '\0';
        }
        p += n;
        while (p < end && *p == '\0') p++;
    }
    return argc;
}

int soul_port_parse_cwd(const void *buf, size_t len, char *out, size_t cap) {
    if (!buf || !out || cap == 0) return -EINVAL;
    if (len < sizeof(struct proc_vnodepathinfo)) return -EINVAL;
    const struct proc_vnodepathinfo *info = (const struct proc_vnodepathinfo *)buf;
    size_t limit = sizeof(info->pvi_cdir.vip_path);
    copy_cstr(out, cap < limit ? cap : limit, info->pvi_cdir.vip_path);
    return 0;
}

int soul_port_pid_args(int32_t pid, char *out, size_t cap) {
    if (!out || cap < 2) return -EINVAL;
    int mib[3] = {CTL_KERN, KERN_PROCARGS2, pid};
    size_t size = 0;
    if (sysctl(mib, 3, NULL, &size, NULL, 0) != 0) return -errno;
    if (size < sizeof(int)) return -ENOENT;
    void *buf = malloc(size);
    if (!buf) return -ENOMEM;
    int rc = 0;
    if (sysctl(mib, 3, buf, &size, NULL, 0) != 0) {
        rc = -errno;
    } else {
        rc = soul_port_parse_args(buf, size, out, cap);
    }
    free(buf);
    return rc;
}

int soul_port_pid_cwd(int32_t pid, char *out, size_t cap) {
    if (!out || cap == 0) return -EINVAL;
    struct proc_vnodepathinfo info;
    memset(&info, 0, sizeof(info));
    int bytes = proc_pidinfo(pid, PROC_PIDVNODEPATHINFO, 0, &info, sizeof(info));
    if (bytes != (int)sizeof(info)) return bytes < 0 ? -errno : -ENOENT;
    return soul_port_parse_cwd(&info, sizeof(info), out, cap);
}

int soul_port_pid_path(int32_t pid, char *out, size_t cap) {
    if (!out || cap == 0) return -EINVAL;
    out[0] = '\0';
    int bytes = proc_pidpath(pid, out, (uint32_t)cap);
    if (bytes <= 0) {
        out[0] = '\0';
        return -errno;
    }
    return 0;
}

int soul_port_pid_name(int32_t pid, char *out, size_t cap) {
    if (!out || cap == 0) return -EINVAL;
    out[0] = '\0';
    int bytes = proc_name(pid, out, (uint32_t)cap);
    if (bytes <= 0) {
        out[0] = '\0';
        return -errno;
    }
    return 0;
}

int soul_port_pid_uid(int32_t pid, uid_t *out) {
    if (!out) return -EINVAL;
    struct proc_bsdinfo info;
    memset(&info, 0, sizeof(info));
    int bytes = proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, sizeof(info));
    if (bytes == (int)sizeof(info)) {
        *out = info.pbi_uid;
        return 0;
    }
    /* 非 root 读 root 进程的完整 bsdinfo 会 EPERM；短结构仍可读，用来拒绝提权目标。 */
    int saved = errno;
    struct proc_bsdshortinfo shortinfo;
    memset(&shortinfo, 0, sizeof(shortinfo));
    int sbytes = proc_pidinfo(pid, PROC_PIDT_SHORTBSDINFO, 0, &shortinfo, sizeof(shortinfo));
    if (sbytes == (int)sizeof(shortinfo)) {
        *out = shortinfo.pbsi_uid;
        return 0;
    }
    return -saved;
}

int soul_port_scan_listeners(soul_listener *out, int cap, int *unreadable_pids) {
    if (!out || cap <= 0) return -EINVAL;
    if (unreadable_pids) *unreadable_pids = 0;

    int guess = proc_listallpids(NULL, 0);
    if (guess <= 0) return -errno;
    size_t pid_cap = (size_t)guess + 64;
    pid_t *pids = (pid_t *)calloc(pid_cap, sizeof(pid_t));
    if (!pids) return -ENOMEM;
    int got = proc_listallpids(pids, (int)(pid_cap * sizeof(pid_t)));
    if (got <= 0) {
        free(pids);
        return -errno;
    }

    const size_t fd_buf_cap = 131072 * sizeof(struct proc_fdinfo);
    struct proc_fdinfo *fd_buf = (struct proc_fdinfo *)malloc(fd_buf_cap);
    int32_t *fd_nums = (int32_t *)malloc(131072 * sizeof(int32_t));
    if (!fd_buf || !fd_nums) {
        free(pids);
        free(fd_buf);
        free(fd_nums);
        return -ENOMEM;
    }

    int count = 0;
    int unreadable = 0;
    for (int i = 0; i < got; i++) {
        pid_t pid = pids[i];
        if (pid <= 0) continue;
        int bytes = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, fd_buf, (int)fd_buf_cap);
        if (bytes <= 0) {
            unreadable++;
            continue;
        }
        int nfds = soul_port_decode_fdlist(fd_buf, (size_t)bytes, fd_nums, 131072);
        if (nfds <= 0) continue;
        if (nfds > 131072) nfds = 131072;

        uid_t uid = 0;
        int uid_ready = 0;
        for (int j = 0; j < nfds; j++) {
            struct socket_fdinfo info;
            memset(&info, 0, sizeof(info));
            int sb = proc_pidfdinfo(pid, fd_nums[j], PROC_PIDFDSOCKETINFO, &info, sizeof(info));
            if (sb != (int)sizeof(info)) continue;
            soul_listener one;
            int ok = soul_port_decode_socketinfo(&info, sizeof(info), pid, &one);
            if (ok != 1) continue;
            if (!uid_ready) {
                if (soul_port_pid_uid(pid, &uid) != 0) uid = (uid_t)-1;
                uid_ready = 1;
            }
            one.uid = (uint32_t)uid;
            if (count < cap) out[count] = one;
            count++;
        }
    }

    free(pids);
    free(fd_buf);
    free(fd_nums);
    if (unreadable_pids) *unreadable_pids = unreadable;
    return count;
}

ssize_t soul_port_raw_fdlist(int32_t pid, void *buf, size_t cap) {
    if (!buf || cap == 0) return -EINVAL;
    int bytes = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, buf, (int)cap);
    return bytes < 0 ? -errno : (ssize_t)bytes;
}

ssize_t soul_port_raw_socketinfo(int32_t pid, int32_t fd, void *buf, size_t cap) {
    if (!buf || cap == 0) return -EINVAL;
    int bytes = proc_pidfdinfo(pid, fd, PROC_PIDFDSOCKETINFO, buf, (int)cap);
    return bytes < 0 ? -errno : (ssize_t)bytes;
}

ssize_t soul_port_raw_procargs(int32_t pid, void *buf, size_t cap) {
    if (!buf || cap == 0) return -EINVAL;
    int mib[3] = {CTL_KERN, KERN_PROCARGS2, pid};
    size_t size = cap;
    if (sysctl(mib, 3, buf, &size, NULL, 0) != 0) return -errno;
    return (ssize_t)size;
}