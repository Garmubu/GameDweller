const { app, BrowserWindow } = require('electron');
const fs = require('fs');
try { fs.mkdirSync('C:\\lab'); } catch (e) {}
const t0 = Date.now(); const log = (m) => { try { fs.appendFileSync('C:\\lab\\el.log', (Date.now() - t0) + ' ' + m + '\n'); } catch (e) {} };
log('start electron=' + process.versions.electron);
app.on('child-process-gone', (e, d) => log('gone ' + JSON.stringify(d)));
app.on('ready', () => {
  const w = new BrowserWindow({ width: 800, height: 600, title: 'GD Lab' });
  w.loadFile ? w.loadFile('index.html') : w.loadURL('file://' + __dirname + '/index.html');
  w.webContents.on('did-finish-load', () => log('loaded'));
  w.webContents.on('console-message', (...a) => log('console ' + a.slice(1).filter(x => typeof x === 'string')[0]));
  let n = 0; setInterval(() => log('tick ' + (++n)), 1000);
});
