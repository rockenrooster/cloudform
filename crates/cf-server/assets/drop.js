// Upload link page (and the "Add files" panel of a folder link that takes files): the sender's
// name, a drop zone, and each file sent in resumable chunks. Retries on bad connections pick up
// where the server says it got to. On a folder link (`cfg.reload`) the page shows the folder again
// once every file arrived, so the new ones are in its list.
(function () {
	'use strict';
	var cfg = JSON.parse(document.getElementById('cfg').textContent);
	var base = '/s/' + cfg.token + '/u';
	var nameBox = document.getElementById('sender');
	var zone = document.getElementById('zone');
	var pick = document.getElementById('pick');
	var list = document.getElementById('sent');
	var errBox = document.getElementById('error');
	var queue = [];
	var running = 0;
	var active = 0;
	var sent = 0;
	var failed = 0;

	try {
		nameBox.value = localStorage.getItem('cf-sender') || '';
	} catch (e) {
		/* private window: just ask again */
	}
	nameBox.addEventListener('input', function () {
		hideError();
		try {
			localStorage.setItem('cf-sender', nameBox.value.trim());
		} catch (e) {
			/* nothing to keep it in */
		}
	});

	function showError(text) {
		errBox.textContent = text;
		errBox.hidden = false;
	}
	function hideError() {
		errBox.hidden = true;
	}

	function size(n) {
		if (n < 1000) return n + ' bytes';
		if (n < 1e6) return Math.round(n / 1e3) + ' KB';
		if (n < 1e9) return (n / 1e6).toFixed(1) + ' MB';
		return (n / 1e9).toFixed(2) + ' GB';
	}

	function el(tag, cls, text) {
		var e = document.createElement(tag);
		if (cls) e.className = cls;
		if (text != null) e.textContent = text;
		return e;
	}

	function add(files) {
		hideError();
		var sender = nameBox.value.trim();
		if (!sender) {
			showError('Add your name first, so they know who sent these.');
			nameBox.focus();
			return;
		}
		for (var i = 0; i < files.length; i++) {
			var f = files[i];
			var li = el('li');
			var row = el('div', 'file');
			var grow = el('div', 'grow');
			grow.appendChild(el('div', 'nm', f.name));
			var bar = el('div', 'bar2');
			var fill = el('span');
			bar.appendChild(fill);
			grow.appendChild(bar);
			var why = el('div', 'why');
			why.hidden = true;
			grow.appendChild(why);
			var st = el('span', 'st', 'Waiting');
			row.appendChild(grow);
			row.appendChild(el('span', 'sz', size(f.size)));
			row.appendChild(st);
			li.appendChild(row);
			list.insertBefore(li, list.firstChild);
			queue.push({ file: f, sender: sender, fill: fill, st: st, why: why, li: li });
		}
		pump();
	}

	function pump() {
		while (running < 2 && queue.length) {
			running++;
			active++;
			send(queue.shift()).then(done, done);
		}
	}
	function done() {
		running--;
		active--;
		pump();
		if (cfg.reload && !active && !queue.length && sent && !failed) {
			setTimeout(function () {
				location.reload();
			}, 1200);
		}
	}

	// One request, with the reply's JSON (or its error message) back.
	function call(method, url, body) {
		return fetch(url, {
			method: method,
			headers: body instanceof Blob ? { 'x-cloudform': '1', 'content-type': 'application/octet-stream' } : { 'x-cloudform': '1', 'content-type': 'application/json' },
			body: body instanceof Blob ? body : JSON.stringify(body),
			credentials: 'same-origin'
		}).then(function (r) {
			return r.text().then(function (t) {
				var j = null;
				try {
					j = t ? JSON.parse(t) : null;
				} catch (e) {
					j = null;
				}
				if (r.ok) return j;
				var err = new Error((j && j.message) || 'Something went wrong (' + r.status + ').');
				err.status = r.status;
				err.detail = j && j.detail;
				throw err;
			});
		});
	}

	function wait(ms) {
		return new Promise(function (res) {
			setTimeout(res, ms);
		});
	}

	// Network trouble and server hiccups are worth another try; a "no" from the server isn't.
	function retryable(e) {
		return !e.status || e.status >= 500 || e.status === 408;
	}

	// How much of a file goes in one piece. A piece counts once all of it has arrived: on a connection
	// that keeps dropping, big ones may never get through; on a good one, small ones waste time.
	var piece = 2097152;
	function smaller() {
		piece = Math.max(262144, piece / 2);
	}

	function send(job) {
		var f = job.file;
		var tries = 0;
		job.st.textContent = 'Starting';
		function again(fn) {
			return fn().catch(function (e) {
				if (!retryable(e) || ++tries > 8) throw e;
				job.st.textContent = 'Connection lost, retrying';
				return wait(Math.min(30000, 1000 * Math.pow(2, tries - 1))).then(function () {
					return again(fn);
				});
			});
		}
		return again(function () {
			return call('POST', base, { name: f.name, size: f.size, sender: job.sender, modified_at: f.lastModified || undefined, p: cfg.p || '' });
		})
			.then(function (st) {
				var id = st.upload_id;
				var biggest = st.chunk_size || 8388608;
				var at = st.offset || 0;
				function next() {
					job.fill.style.width = (f.size ? (100 * at) / f.size : 100) + '%';
					if (at >= f.size) return null;
					job.st.textContent = Math.floor((100 * at) / Math.max(1, f.size)) + '%';
					return again(function () {
						var began = Date.now();
						return call('PUT', base + '/' + id + '?offset=' + at, f.slice(at, at + Math.min(piece, biggest))).then(
							function (r) {
								var took = Date.now() - began;
								if (took < 2000) piece = Math.min(biggest, piece * 2);
								else if (took > 15000) smaller();
								return r;
							},
							function (e) {
								// The server got further (or less far) than this page thinks: carry on from there.
								if (e.status === 409 && e.detail && typeof e.detail.offset === 'number') return { offset: e.detail.offset };
								if (!e.status) smaller();
								throw e;
							}
						);
					}).then(function (r) {
						at = r.offset;
						tries = 0;
						return next();
					});
				}
				return Promise.resolve(next()).then(function () {
					job.st.textContent = 'Finishing';
					return again(function () {
						return call('POST', base + '/' + id + '/commit');
					});
				});
			})
			.then(function (r) {
				job.fill.style.width = '100%';
				job.st.className = 'st ok';
				job.st.textContent = r && r.name && r.name !== f.name ? 'Sent as ' + r.name : 'Sent';
				sent++;
			})
			.catch(function (e) {
				failed++;
				job.st.className = 'st bad';
				job.st.textContent = 'Not sent';
				job.why.textContent = e.message;
				job.why.hidden = false;
			});
	}

	zone.addEventListener('click', function () {
		pick.click();
	});
	zone.addEventListener('keydown', function (e) {
		if (e.key === 'Enter' || e.key === ' ') {
			e.preventDefault();
			pick.click();
		}
	});
	pick.addEventListener('change', function () {
		add(pick.files);
		pick.value = '';
	});
	['dragenter', 'dragover'].forEach(function (t) {
		zone.addEventListener(t, function (e) {
			e.preventDefault();
			zone.classList.add('over');
		});
	});
	['dragleave', 'drop'].forEach(function (t) {
		zone.addEventListener(t, function () {
			zone.classList.remove('over');
		});
	});
	zone.addEventListener('drop', function (e) {
		e.preventDefault();
		if (e.dataTransfer && e.dataTransfer.files.length) add(e.dataTransfer.files);
	});
	// Dropping anywhere else on the page shouldn't open the file instead.
	window.addEventListener('dragover', function (e) {
		e.preventDefault();
	});
	window.addEventListener('drop', function (e) {
		e.preventDefault();
	});
	window.addEventListener('beforeunload', function (e) {
		if (active || queue.length) {
			e.preventDefault();
			e.returnValue = '';
		}
	});
})();
