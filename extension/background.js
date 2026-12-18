// Speed Download Manager - ekstensi browser
// Dibuat oleh Muhammad Khairil — Instagram @karfeedd — https://saweria.co/kardebleach

const API = 'http://127.0.0.1:47321';
const HEADERS = { 'X-SDM-Client': 'extension', 'Content-Type': 'application/json' };
const DEFAULT_EXTS = '3gp 7z aac ace apk aif arj asf avi bin bz2 deb dmg exe flac flv gz gzip img iso jar m4a m4v mkv mov mp3 mp4 mpeg mpg msi msu ogg ogv pdf ppt pptx doc docx xls xlsx r0* r1* rar rpm sea sit sitx tar tgz tif tiff torrent wav webm wma wmv xz z zip zst'.split(' ');
// Situs streaming yang melarang pengunduhan: tidak dideteksi dan tidak ditangkap
const BLOCKED = [/(^|\.)youtube\.com$/, /(^|\.)youtu\.be$/, /(^|\.)googlevideo\.com$/, /(^|\.)ytimg\.com$/,
  /(^|\.)netflix\.com$/, /(^|\.)nflxvideo\.net$/, /(^|\.)disneyplus\.com$/, /(^|\.)hotstar\.com$/,
  /(^|\.)primevideo\.com$/, /(^|\.)spotify\.com$/, /(^|\.)scdn\.co$/, /(^|\.)vidio\.com$/, /(^|\.)viu\.com$/,
  /(^|\.)iq\.com$/, /(^|\.)wetv\.vip$/, /(^|\.)hbomax\.com$/, /(^|\.)max\.com$/, /(^|\.)vision\.plus$/];

let exts = DEFAULT_EXTS;
let lastAlt = 0;
chrome.storage.local.get({ exts: null }).then((r) => { if (Array.isArray(r.exts) && r.exts.length) exts = r.exts; });

function hostBlocked(url) {
  try { const h = new URL(url).hostname; return BLOCKED.some((re) => re.test(h)); } catch (_) { return true; }
}
function extOf(name) {
  const m = /\.([a-z0-9]{1,6})$/i.exec(name || '');
  return m ? m[1].toLowerCase() : '';
}
function matchesExt(ext) {
  if (!ext) return false;
  return exts.some((p) => (p.endsWith('*') ? ext.startsWith(p.slice(0, -1)) : p === ext));
}
async function isEnabled() {
  const r = await chrome.storage.local.get({ enabled: true });
  return r.enabled;
}

async function ping() {
  try {
    const ctl = new AbortController();
    const t = setTimeout(() => ctl.abort(), 1200);
    const r = await fetch(API + '/ping', { headers: HEADERS, signal: ctl.signal });
    clearTimeout(t);
    if (!r.ok) return null;
    const j = await r.json();
    if (Array.isArray(j.exts) && j.exts.length) { exts = j.exts; chrome.storage.local.set({ exts }); }
    return j;
  } catch (_) { return null; }
}

async function cookieHeader(url) {
  try {
    const list = await chrome.cookies.getAll({ url });
    return list.map((c) => c.name + '=' + c.value).join('; ');
  } catch (_) { return ''; }
}

async function sendToApp(url, filename, referrer, fileSize) {
  const body = {
    url,
    filename: filename || null,
    referrer: referrer || null,
    cookies: await cookieHeader(url),
    userAgent: navigator.userAgent,
    fileSize: fileSize > 0 ? fileSize : null,
  };
  try {
    const r = await fetch(API + '/add', { method: 'POST', headers: HEADERS, body: JSON.stringify(body) });
    return r.ok;
  } catch (_) { return false; }
}

// ---------------------------------------------------------------- tangkap unduhan
chrome.downloads.onDeterminingFilename.addListener((item, suggest) => {
  suggest(); // nama bawaan browser tetap dipakai kalau kita tidak mengambil alih
  handleDownload(item);
});

async function handleDownload(item) {
  if (item.byExtensionId === chrome.runtime.id) return; // unduhan cadangan dari ekstensi ini
  if (Date.now() - lastAlt < 4000) return;               // Alt + klik = lewati
  if (!(await isEnabled())) return;
  const url = item.finalUrl || item.url;
  if (!/^https?:/i.test(url) || hostBlocked(url)) return;
  if (item.state && item.state !== 'in_progress') return;
  const name = (item.filename || '').split(/[\\/]/).pop();
  let pathExt = '';
  try { pathExt = extOf(new URL(url).pathname); } catch (_) {}
  if (!matchesExt(extOf(name)) && !matchesExt(pathExt)) return;
  const ok = await sendToApp(url, name, item.referrer, item.fileSize || item.totalBytes);
  if (ok) {
    try { await chrome.downloads.cancel(item.id); } catch (_) {}
    try { await chrome.downloads.erase({ id: item.id }); } catch (_) {}
  }
  // kalau aplikasi tidak berjalan, browser tetap mengunduh seperti biasa
}

// ---------------------------------------------------------------- menu klik kanan
chrome.runtime.onInstalled.addListener(() => {
  const id = (chrome.i18n.getUILanguage() || '').toLowerCase().startsWith('id');
  chrome.contextMenus.create({
    id: 'sdm-download',
    title: id ? 'Unduh dengan Speed Download Manager' : 'Download with Speed Download Manager',
    contexts: ['link', 'video', 'audio', 'image'],
  });
});

chrome.contextMenus.onClicked.addListener(async (info) => {
  if (info.menuItemId !== 'sdm-download') return;
  const url = info.linkUrl || info.srcUrl;
  if (!url || !/^https?:/i.test(url)) return;
  if (info.srcUrl && !info.linkUrl && hostBlocked(url)) return;
  const ok = await sendToApp(url, null, info.pageUrl, 0);
  if (!ok) chrome.downloads.download({ url });
});

// ---------------------------------------------------------------- deteksi video/audio di halaman
const MEDIA_MIN = 300 * 1024;
const pending = new Map();

function header(headers, name) {
  const h = (headers || []).find((x) => x.name.toLowerCase() === name);
  return h ? h.value : '';
}

chrome.webRequest.onHeadersReceived.addListener(
  (d) => {
    if (d.tabId < 0 || (d.statusCode !== 200 && d.statusCode !== 206)) return;
    const ct = header(d.responseHeaders, 'content-type').toLowerCase();
    if (!/^(video|audio)\//.test(ct) || /mpegurl|dash|mp2t/.test(ct)) return;
    if (/\.(m3u8|mpd|ts|m4s)(\?|$)/i.test(d.url) || hostBlocked(d.url)) return;
    let size = 0;
    const cr = header(d.responseHeaders, 'content-range');
    if (cr && cr.includes('/')) size = parseInt(cr.split('/').pop(), 10) || 0;
    if (!size) size = parseInt(header(d.responseHeaders, 'content-length'), 10) || 0;
    if (size && size < MEDIA_MIN) return;
    addMedia(d.tabId, { url: d.url, type: ct.split(';')[0], size, initiator: d.initiator || '' });
  },
  { urls: ['<all_urls>'], types: ['media', 'xmlhttprequest', 'object', 'other'] },
  ['responseHeaders']
);

async function addMedia(tabId, m) {
  try {
    const tab = await chrome.tabs.get(tabId);
    if (tab.url && hostBlocked(tab.url)) return;
    m.referrer = tab.url || '';
  } catch (_) { return; }
  const key = 'media_' + tabId;
  // serialisasi per tab supaya tidak saling menimpa
  const prev = pending.get(key) || Promise.resolve();
  const next = prev.then(async () => {
    const r = await chrome.storage.session.get({ [key]: [] });
    const list = r[key];
    const base = m.url.split('#')[0];
    if (list.some((x) => x.url.split('#')[0] === base)) return;
    let name = '';
    try { name = decodeURIComponent(new URL(m.url).pathname.split('/').pop() || ''); } catch (_) {}
    m.name = name || 'media.' + (m.type.split('/')[1] || 'bin');
    list.push(m);
    await chrome.storage.session.set({ [key]: list.slice(-30) });
    chrome.action.setBadgeBackgroundColor({ color: '#0E8CDC', tabId });
    chrome.action.setBadgeText({ text: String(Math.min(list.length, 99)), tabId });
  });
  pending.set(key, next.catch(() => {}));
}

chrome.tabs.onUpdated.addListener((tabId, info) => {
  if (info.status === 'loading' && info.url) {
    chrome.storage.session.remove('media_' + tabId);
    chrome.action.setBadgeText({ text: '', tabId });
  }
});
chrome.tabs.onRemoved.addListener((tabId) => chrome.storage.session.remove('media_' + tabId));

// ---------------------------------------------------------------- pesan dari popup / content script
chrome.runtime.onMessage.addListener((msg, _sender, reply) => {
  if (msg.type === 'altClick') { lastAlt = Date.now(); return; }
  if (msg.type === 'ping') { ping().then((r) => reply({ ok: !!r, version: r && r.version })); return true; }
  if (msg.type === 'sendMedia') {
    sendToApp(msg.url, msg.name, msg.referrer, msg.size || 0).then((ok) => reply({ ok }));
    return true;
  }
});
