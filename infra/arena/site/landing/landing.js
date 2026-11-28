// Landing page: open a match by id, and list the gateway's open matches (GET /v1/worlds, same origin). Text only
// (textContent), ids checked against the spectator's own pattern; no third-party requests.
(function () {
  var ID = /^[A-Za-z0-9_-]{3,80}$/;
  var form = document.getElementById('go');
  form.addEventListener('submit', function (e) {
    e.preventDefault();
    var id = document.getElementById('rid').value.trim();
    if (ID.test(id)) location.href = '/arena/' + encodeURIComponent(id);
  });
  var list = document.getElementById('live');
  fetch('/v1/worlds', { credentials: 'omit' })
    .then(function (r) { return r.ok ? r.json() : []; })
    .then(function (ws) {
      if (!Array.isArray(ws)) return;
      var open = ws.filter(function (w) { return w && typeof w.id === 'string' && ID.test(w.id) && w.phase !== 'ended'; }).slice(0, 8);
      // the main buttons point at the first open match (the spectator needs a match id: /arena/<id>, /2d/?world=<id>)
      if (open.length) {
        document.getElementById('watch3d').href = '/arena/' + encodeURIComponent(open[0].id);
        document.getElementById('watch2d').href = '/2d/?world=' + encodeURIComponent(open[0].id);
      }
      open.forEach(function (w) {
          var li = document.createElement('li');
          var code = document.createElement('code'); code.textContent = w.id; li.appendChild(code);
          var info = document.createElement('span');
          info.textContent = [w.phase, typeof w.beat === 'number' ? 'beat ' + w.beat : '', typeof w.seats === 'number' ? w.seats + ' agents' : ''].filter(Boolean).join(' · ');
          li.appendChild(info);
          var a3 = document.createElement('a'); a3.href = '/arena/' + encodeURIComponent(w.id); a3.textContent = '3D'; li.appendChild(a3);
          var a2 = document.createElement('a'); a2.href = '/2d/?world=' + encodeURIComponent(w.id); a2.textContent = '2D'; li.appendChild(a2);
          list.appendChild(li);
      });
    })
    .catch(function () { /* the gateway is down or not deployed: the page still links to the spectator */ });
})();
