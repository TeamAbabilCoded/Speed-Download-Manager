const isId = (navigator.language || '').toLowerCase().startsWith('id');
const T = isId ? {
  ok: 'Terhubung ke aplikasi', bad: 'Aplikasi belum dibuka', capture: 'Tangkap unduhan otomatis',
  media: 'Video & audio di halaman ini', none: 'Belum ada media terdeteksi. Putar videonya dulu.',
  dl: 'Unduh', sent: 'Terkirim ✓', fail: 'Gagal', by: 'Dibuat oleh', coffee: '☕ Traktir kopi (Saweria)', unknown: 'ukuran ?'
} : {
  ok: 'Connected to the app', bad: 'App is not running', capture: 'Capture downloads automatically',
  media: 'Video & audio on this page', none: 'No media detected yet. Play the video first.',
  dl: 'Download', sent: 'Sent ✓', fail: 'Failed', by: 'Made by', coffee: '☕ Buy me a coffee (Saweria)', unknown: 'size ?'
};

document.getElementById('lblCapture').textContent = T.capture;
document.getElementById('lblMedia').textContent = T.media;
document.getElementById('lblBy').textContent = T.by;
document.getElementById('lblCoffee').textContent = T.coffee;

document.querySelectorAll('a[data-url]').forEach((a) =>
  a.addEventListener('click', (e) => { e.preventDefault(); chrome.tabs.create({ url: a.dataset.url }); }));

const cb = document.getElementById('enabled');
chrome.storage.local.get({ enabled: true }).then((r) => (cb.checked = r.enabled));
cb.addEventListener('change', () => chrome.storage.local.set({ enabled: cb.checked }));

chrome.runtime.sendMessage({ type: 'ping' }, (r) => {
  const st = document.getElementById('status');
  const ok = r && r.ok;
  st.className = 'status ' + (ok ? 'ok' : 'bad');
  document.getElementById('statusText').textContent = ok ? T.ok + (r.version ? ' (v' + r.version + ')' : '') : T.bad;
});

function fmt(b) {
  if (!b) return T.unknown;
  const u = ['B', 'KB', 'MB', 'GB']; let i = 0;
  while (b >= 1024 && i < 3) { b /= 1024; i++; }
  return b.toFixed(i ? 1 : 0) + ' ' + u[i];
}

(async () => {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  const box = document.getElementById('media');
  const key = 'media_' + (tab ? tab.id : -1);
  const r = await chrome.storage.session.get({ [key]: [] });
  const list = r[key];
  if (!list.length) { box.innerHTML = '<div class="empty"></div>'; box.firstChild.textContent = T.none; return; }
  for (const m of list.slice().reverse()) {
    const row = document.createElement('div'); row.className = 'item';
    const info = document.createElement('div'); info.className = 'info';
    const n = document.createElement('div'); n.className = 'name'; n.textContent = m.name; n.title = m.url;
    const meta = document.createElement('div'); meta.className = 'meta'; meta.textContent = m.type + ' · ' + fmt(m.size);
    info.append(n, meta);
    const btn = document.createElement('button'); btn.textContent = T.dl;
    btn.addEventListener('click', () => {
      btn.disabled = true;
      chrome.runtime.sendMessage({ type: 'sendMedia', url: m.url, name: m.name, referrer: m.referrer, size: m.size }, (res) => {
        btn.textContent = res && res.ok ? T.sent : T.fail;
      });
    });
    row.append(info, btn); box.append(row);
  }
})();
