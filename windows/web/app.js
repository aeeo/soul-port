/*
 * SoulPort Windows 面板。
 *
 * 所有进程信息（命令行、路径、进程名）都来自本机其他进程，是不可信数据：
 * 只用 textContent 写进 DOM，不拼 innerHTML，不执行任何来自数据的字符串。
 * 采样只在页面加载/窗口获得焦点（=打开面板）、点刷新、结束进程前后发生；没有定时器。
 */
(function () {
  'use strict';

  const tauriCore = window.__TAURI__ && window.__TAURI__.core;
  const invoke = tauriCore && typeof tauriCore.invoke === 'function' ? tauriCore.invoke.bind(tauriCore) : null;

  const REASON_LABELS = {
    pid1: '系统进程（pid 1），不可结束',
    systemProcess: '系统进程，不可结束',
    selfProcess: '自身进程，不可结束',
    permission: '其他用户或权限不足，只读',
    notListening: '已不在监听',
    ambiguous: '同端口有多个进程，请按 pid 结束',
    mismatch: 'pid 与端口不匹配',
    needsConfirm: '需要二次确认',
    unsupportedSignal: '不支持的操作',
  };

  const els = {
    count: document.getElementById('count'),
    sampled: document.getElementById('sampled'),
    refresh: document.getElementById('refresh'),
    status: document.getElementById('status'),
    list: document.getElementById('list'),
    empty: document.getElementById('empty'),
    hidden: document.getElementById('hidden'),
    version: document.getElementById('version'),
    modal: document.getElementById('modal'),
    modalProcess: document.getElementById('modal-process'),
    modalPid: document.getElementById('modal-pid'),
    modalPort: document.getElementById('modal-port'),
    modalCwd: document.getElementById('modal-cwd'),
    modalCancel: document.getElementById('modal-cancel'),
    modalConfirm: document.getElementById('modal-confirm'),
  };

  let currentReport = null;
  let busy = false;
  let pending = null;

  function span(className, text) {
    const node = document.createElement('span');
    node.className = className;
    node.textContent = text;
    return node;
  }

  function button(label, className, onClick) {
    const node = document.createElement('button');
    node.type = 'button';
    node.className = className;
    node.textContent = label;
    node.addEventListener('click', onClick);
    return node;
  }

  function errorText(error) {
    if (typeof error === 'string') return error;
    if (error && typeof error.message === 'string') return error.message;
    return String(error);
  }

  function reasonLabel(reason) {
    return REASON_LABELS[reason] || reason || '未知原因';
  }

  function setStatus(kind, text) {
    els.status.hidden = !text;
    els.status.textContent = text || '';
    els.status.className = 'status' + (kind ? ' status-' + kind : '');
  }

  function clearStatus() {
    setStatus('', '');
  }

  function renderHidden(report) {
    const parts = [];
    for (const item of report.unavailable || []) {
      if (item.reason === 'other-user') {
        parts.push(`${item.count} 个其他用户进程`);
      } else if (item.reason === 'permission') {
        parts.push(`${item.count} 个不可读进程`);
      } else {
        parts.push(`${item.count} 个 ${item.reason}`);
      }
    }
    els.hidden.textContent = parts.length ? `已隐藏：${parts.join('，')}` : '';
    els.hidden.title = parts.length ? '只显示当前用户 SID 的监听进程，其余不计入列表' : '';
  }

  function renderRecord(record) {
    const row = document.createElement('article');
    row.className = 'row';

    const main = document.createElement('div');
    main.className = 'row-main';

    const head = document.createElement('div');
    head.className = 'row-head';
    head.appendChild(span('port', String(record.port)));
    const processName = record.process || '未知进程';
    const processNode = span('process', processName);
    processNode.title = record.executable || processName;
    head.appendChild(processNode);
    head.appendChild(span('pid', `pid ${record.pid == null ? '—' : record.pid}`));
    if (record.alsoIPv6) {
      const badge = span('badge', 'v4+v6');
      badge.title = '同一进程同时监听 IPv4 与 IPv6';
      head.appendChild(badge);
    }
    main.appendChild(head);

    const pathText = record.cwd || record.executable || '未知来源';
    const pathNode = document.createElement('div');
    pathNode.className = 'row-path';
    pathNode.textContent = pathText;
    pathNode.title = record.executable || record.cwd || pathText;
    main.appendChild(pathNode);

    if (record.commandLine) {
      const commandNode = document.createElement('div');
      commandNode.className = 'row-cmd';
      commandNode.textContent = record.commandLine;
      commandNode.title = record.commandLine;
      main.appendChild(commandNode);
    }
    row.appendChild(main);

    const reason = record.reason ? reasonLabel(record.reason) : '';
    const actions = document.createElement('div');
    actions.className = 'row-actions';
    if (reason) {
      const reasonNode = span('reason', reason);
      reasonNode.title = reason;
      actions.appendChild(reasonNode);
    }

    const buttons = document.createElement('div');
    buttons.className = 'row-buttons';
    buttons.appendChild(button('复制', 'btn', () => copyPort(record.port)));
    buttons.appendChild(button('打开', 'btn', () => openPort(record.port)));
    const killButton = button('结束进程', 'btn btn-danger', () => openKillModal(record));
    const killDisabled = !record.canKill || record.pid == null;
    killButton.disabled = killDisabled;
    if (killDisabled) {
      killButton.title = reason || '不可结束';
    } else {
      killButton.title = 'Windows 上为强制结束，会二次确认';
    }
    buttons.appendChild(killButton);
    actions.appendChild(buttons);
    row.appendChild(actions);

    return row;
  }

  function renderGroup(group, records) {
    const section = document.createElement('section');
    section.className = 'group';

    const header = document.createElement('div');
    header.className = 'group-head';
    const label = span('group-label', group.label);
    label.title = group.key;
    header.appendChild(label);
    header.appendChild(span('group-count', String(records.length)));
    section.appendChild(header);

    for (const record of records) {
      section.appendChild(renderRecord(record));
    }
    return section;
  }

  function render(report) {
    currentReport = report;
    els.count.textContent = `${report.ports.length} 个监听`;
    els.sampled.textContent = `${report.sampledMs}ms`;
    els.list.replaceChildren();
    renderHidden(report);

    if (report.ports.length === 0) {
      els.list.hidden = true;
      els.empty.hidden = false;
      clearStatus();
      if (pending) {
        closeModal();
        setStatus('notice', '已重新采样，目标已不在监听，已取消结束操作');
      }
      return;
    }
    els.list.hidden = false;
    els.empty.hidden = true;

    const byGroup = new Map();
    for (const group of report.groups) {
      byGroup.set(group.key, []);
    }
    for (const record of report.ports) {
      const key = record.groupKey || 'unknown';
      if (!byGroup.has(key)) {
        byGroup.set(key, []);
      }
      byGroup.get(key).push(record);
    }

    for (const group of report.groups) {
      const records = byGroup.get(group.key) || [];
      if (records.length === 0) continue;
      // 一个端口可能被多个 pid 同时监听：按记录展开，不按端口去重。
      records.sort((lhs, rhs) => {
        if (lhs.port !== rhs.port) return lhs.port - rhs.port;
        return (lhs.pid == null ? 0 : lhs.pid) - (rhs.pid == null ? 0 : rhs.pid);
      });
      els.list.appendChild(renderGroup(group, records));
    }
    clearStatus();
    if (pending) {
      closeModal();
      setStatus('notice', '已重新采样，请重新确认结束操作');
    }
  }

  async function refresh() {
    if (!invoke) {
      setStatus('error', '请在 SoulPort 应用内打开此面板');
      return;
    }
    if (busy) return;
    busy = true;
    els.refresh.disabled = true;
    els.refresh.classList.add('spinning');
    try {
      const report = await invoke('ui_sample');
      render(report);
    } catch (error) {
      setStatus('error', `采样失败：${errorText(error)}`);
      if (!currentReport) {
        els.list.replaceChildren();
        els.empty.hidden = true;
      }
    } finally {
      busy = false;
      els.refresh.disabled = false;
      els.refresh.classList.remove('spinning');
    }
  }

  async function copyPort(port) {
    const text = String(port);
    try {
      await navigator.clipboard.writeText(text);
      setStatus('notice', `已复制端口 ${port}`);
    } catch (error) {
      const textarea = document.createElement('textarea');
      textarea.value = text;
      textarea.setAttribute('readonly', '');
      textarea.style.position = 'fixed';
      textarea.style.opacity = '0';
      document.body.appendChild(textarea);
      textarea.select();
      let copied = false;
      try {
        copied = document.execCommand('copy');
      } catch (fallbackError) {
        copied = false;
      }
      textarea.remove();
      setStatus(copied ? 'notice' : 'error', copied ? `已复制端口 ${port}` : '复制失败');
    }
  }

  async function openPort(port) {
    try {
      await invoke('ui_open', { port });
    } catch (error) {
      setStatus('error', `打开失败：${errorText(error)}`);
    }
  }

  function openKillModal(record) {
    pending = record;
    els.modalProcess.textContent = record.process || '未知进程';
    els.modalPid.textContent = record.pid == null ? '—' : String(record.pid);
    els.modalPort.textContent = String(record.port);
    els.modalCwd.textContent = record.cwd || record.executable || '—';
    els.modal.hidden = false;
    els.modalCancel.disabled = false;
    els.modalConfirm.disabled = false;
    els.modalCancel.focus();
  }

  function closeModal() {
    els.modal.hidden = true;
    pending = null;
  }

  async function confirmKill() {
    if (!pending) return;
    const record = pending;
    els.modalConfirm.disabled = true;
    els.modalCancel.disabled = true;
    try {
      const result = await invoke('ui_kill', { pid: record.pid, port: record.port });
      closeModal();
      await refresh();
      if (!result.allowed) {
        const extra = result.message ? `（${result.message}）` : '';
        setStatus('error', `已拒绝：${reasonLabel(result.reason)}${extra}`);
      } else if (result.killed && result.verified) {
        setStatus('notice', `已强制结束 pid ${result.pid}，端口 ${result.port} 已释放`);
      } else if (result.killed) {
        setStatus(
          'notice',
          result.message || `已强制结束 pid ${result.pid}，但 1.5 秒内端口仍在监听`,
        );
      } else {
        setStatus('error', result.message || '结束进程失败');
      }
    } catch (error) {
      closeModal();
      setStatus('error', `结束进程失败：${errorText(error)}`);
    } finally {
      els.modalConfirm.disabled = false;
      els.modalCancel.disabled = false;
    }
  }

  async function loadInfo() {
    if (!invoke) return;
    try {
      const info = await invoke('ui_info');
      els.version.textContent = info && info.version ? `v${info.version}` : '';
    } catch (error) {
      // 版本号只是展示，读不到不影响采样。
    }
  }

  function init() {
    els.refresh.addEventListener('click', () => refresh());
    els.modalCancel.addEventListener('click', closeModal);
    els.modalConfirm.addEventListener('click', confirmKill);
    els.modal.addEventListener('click', (event) => {
      if (event.target === els.modal) closeModal();
    });
    document.addEventListener('keydown', (event) => {
      if (event.key !== 'Escape') return;
      if (!els.modal.hidden) {
        closeModal();
      } else if (invoke) {
        invoke('ui_hide').catch(() => {});
      }
    });
    // 打开面板（显示窗口并聚焦）时浏览器会派发 focus；不轮询、不设定时器。
    window.addEventListener('focus', () => {
      if (!busy) refresh();
    });
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'visible' && !busy) refresh();
    });
    loadInfo();
    refresh();
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();
