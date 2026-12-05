export function adminPage(): Response {
  const nonce = crypto.randomUUID();
  return new Response(`<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>Piton 管理</title>
<style nonce="${nonce}">body{font:16px system-ui;max-width:840px;margin:60px auto;padding:24px;background:#f5f5f2;color:#202422}input,button{font:inherit;padding:10px;margin:4px 0}input{width:min(95%,480px)}pre{white-space:pre-wrap;background:white;padding:20px;border-radius:10px}small{display:block;color:#555}</style>
<h1>Piton</h1><p>检查链接空间与设备连接状态。</p><form id="login"><label>管理密钥<br><input id="key" type="password" autocomplete="off" required></label><br><button>刷新状态</button></form><small>密钥仅用于本次请求；不存储到浏览器。</small><pre id="status" aria-live="polite">尚未连接</pre>
<script nonce="${nonce}">document.querySelector('#login').addEventListener('submit',async e=>{e.preventDefault();const input=document.querySelector('#key');const key=input.value;input.value='';const status=document.querySelector('#status');status.textContent='正在连接…';try{const r=await fetch('/admin/status',{headers:{Authorization:'Bearer '+key},cache:'no-store',redirect:'error'});status.textContent=r.ok?JSON.stringify(await r.json(),null,2):'连接失败（'+r.status+'）';}catch{status.textContent='无法连接服务器';}});</script></html>`, {
    headers: { "content-type": "text/html; charset=utf-8", "cache-control": "no-store", "x-content-type-options": "nosniff",
      "content-security-policy": `default-src 'none'; script-src 'nonce-${nonce}'; style-src 'nonce-${nonce}'; connect-src 'self'; form-action 'none'; frame-ancestors 'none'; base-uri 'none'`, "referrer-policy": "no-referrer" }
  });
}
