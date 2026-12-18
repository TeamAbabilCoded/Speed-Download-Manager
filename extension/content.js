// Alt + klik pada tautan = biarkan browser yang mengunduh (lewati Speed Download Manager sekali)
document.addEventListener('click', (e) => {
  if (e.altKey) { try { chrome.runtime.sendMessage({ type: 'altClick' }); } catch (_) {} }
}, true);
