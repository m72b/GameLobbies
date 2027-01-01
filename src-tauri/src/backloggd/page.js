// GameLobbies's reader for Backloggd pages. Rust runs it with WebView2's ExecuteScript as
// `(<this file>)(op, arg)` and treats whatever comes back as untrusted. It returns plain data only:
// no page text, nothing from the login page, and of the log editor only the values of the fields
// in SEL.form (`fields`), read only for a game whose fields the user asked for. Every selector
// GameLobbies relies on is in SEL. Clicks go only to the names in `target`, and never to an element
// that is, holds or sits in one of SEL.forbidden or looks like a delete control (`dangerous`).

(function (op, arg) {
  'use strict';

  var SEL = {
    genuine: '#nav-bar-search, .nav-bar-search, [id^="nav-bar-search"], [class*="nav-bar-search"], meta[name="csrf-token"]',
    welcomeUser: '#welcome-banner a[href^="/u/"]',
    login: '#user_login',
    consentRoot: '.fc-consent-root',
    consentDecline: '.fc-cta-do-not-consent',
    logButton: '.side-section .d-none.d-md-flex .log-editor-btn',
    baseLink: ".side-section p a[href^='/games/']",
    editor: '#journal-game-modal',
    journalTab: '#journal-nav',
    jumpToday: '#jump-to-today',
    monthPrev: '#month-prev',
    anyDay: 'td.fc-daygrid-day[data-date]:not(.fc-day-other)',
    event: '.fc-event',
    dialog: '#playthrough-modal-content',
    hours: '#play_date_hours',
    minutes: '#play_date_minutes',
    startBox: '#is_start_session',
    startLabel: "label[for='is_start_session']",
    update: '#play-date-update',
    startedOn: '#started-on-datepicker',
    save: '#btn-save-log',
    saveButton: 'button.save-log',
    dialogRequest: '/open-date-modal/',
    form: {
      main: '#log-editor-full',
      logs: '#playthrough-container',
      logButton: 'button[playthrough_id]',
      currentLog: '#current_playthrough',
      playToggle: '#play_toggle_checkbox',
      playLabel: '#play-toggle-label',
      statusInput: '#status',
      statusSelector: '#game-status-selector',
      playTypeModal: '#play-type-modal',
      ratingPrefix: 'rating_modal_',
      finishedOn: '#finished-on-datepicker',
      platform: '#playthrough_platform',
      platformMenu: '#bs-select-1',
      platformOptionPrefix: 'bs-select-1-',
      platformToggle: '#platform-picker-col button.dropdown-toggle',
      mastered: '#playthrough-mastered',
      tracking: '#time-tracking-checkbox',
      trackingOpen: '#time-tracking-expanded',
      playedHours: '#playthrough-time-played-hours',
      playedMinutes: '#playthrough-time-played-minutes',
      finishedHours: '#playthrough-time-finished-hours',
      finishedMinutes: '#playthrough-time-finished-minutes',
      syncSessions: '#playthrough-use-sessions-time',
      review: '#review',
      spoilers: '#log_spoilers_checkbox'
    },
    playTypes: ['played', 'completed', 'retired', 'shelved', 'abandoned'],
    forbidden: ['delete-playthrough-btn', 'btn-destroy-all-logs-v2', 'new-log-btn', 'library-entry-editor-remove', 'overflow-dropdown', 'switch-editor-to-quick'],
    toggles: {
      played: '#play_toggle_checkbox',
      playing: '#playing_toggle_checkbox',
      backlog: '#backlog_toggle_checkbox',
      wishlist: '#wishlist_toggle_checkbox'
    },
    statusCandidates: [
      '[data-status]',
      '[data-play-type]',
      '.play-type-btn',
      '.status-btn',
      '.journal-status button',
      'input[type="radio"][name*="status"]',
      'input[type="radio"][name*="play_type"]'
    ],
    controls: 'button, a, label, input[type="radio"], input[type="checkbox"], [role="button"], [role="tab"], [role="radio"], [role="menuitem"]'
  };
  var STATUS_WORDS = ['Playing', 'Played', 'Completed', 'Retired', 'Shelved', 'Abandoned', 'Backlog', 'Wishlist'];
  var DAY = /^\d{4}-\d{2}-\d{2}$/;
  var LOADS = '__gameLobbiesDialogLoads';

  function one(selector, root) {
    return (root || document).querySelector(selector);
  }

  function shown(el) {
    if (!el || !el.isConnected || el.getClientRects().length === 0) return false;
    var style = getComputedStyle(el);
    return style.visibility !== 'hidden' && style.display !== 'none';
  }

  function dayCell(day) {
    if (typeof day !== 'string' || !DAY.test(day)) return null;
    return one("td.fc-daygrid-day[data-date='" + day + "']:not(.fc-day-other)");
  }

  function label(el) {
    var text = el.getAttribute('aria-label') || '';
    if (!text && el.tagName === 'INPUT') {
      var own = el.labels && el.labels.length ? el.labels[0] : null;
      text = own ? own.textContent : '';
    }
    if (!text) text = el.textContent || '';
    return String(text).replace(/\s+/g, ' ').trim();
  }

  function control(el) {
    if (el.tagName === 'LABEL' && el.control) return el.control;
    return el;
  }

  function on(el) {
    var attr = function (name) { return el.getAttribute(name) === 'true'; };
    if (el.checked === true || attr('aria-pressed') || attr('aria-checked') || attr('aria-selected')) return true;
    var cls = typeof el.className === 'string' ? el.className : '';
    return /(^|\s)(active|selected|checked)(\s|$)/.test(cls);
  }

  function statusControls() {
    var editor = one(SEL.editor);
    var found = [];
    if (!shown(editor)) return found;
    var seen = [];
    var nodes = [];
    SEL.statusCandidates.concat([SEL.controls]).forEach(function (selector) {
      editor.querySelectorAll(selector).forEach(function (el) { nodes.push(el); });
    });
    nodes.forEach(function (el) {
      var word = label(el);
      if (STATUS_WORDS.indexOf(word) < 0) return;
      var ctl = control(el);
      if (seen.indexOf(ctl) >= 0) return;
      for (var i = 0; i < found.length; i++) {
        if (found[i].word === word && (found[i].el.contains(ctl) || ctl.contains(found[i].el))) return;
      }
      seen.push(ctl);
      found.push({ word: word, el: ctl, click: el });
    });
    return found;
  }

  function toggles() {
    var editor = one(SEL.editor);
    if (!shown(editor)) return null;
    var found = {};
    for (var word in SEL.toggles) {
      var all = editor.querySelectorAll(SEL.toggles[word]);
      if (all.length !== 1 || all[0].type !== 'checkbox') return null;
      found[word] = all[0];
    }
    return found;
  }

  function statusRead() {
    var counts = {};
    var active = [];
    var exact = toggles();
    if (exact) {
      for (var word in exact) {
        counts[word] = 1;
        if (exact[word].checked) active.push(word);
      }
      return { known: true, counts: counts, active: active };
    }
    statusControls().forEach(function (c) {
      var w = c.word.toLowerCase();
      counts[w] = (counts[w] || 0) + 1;
      var labelled = c.el.labels && c.el.labels.length ? c.el.labels[0] : null;
      if (on(c.el) || (labelled && on(labelled))) active.push(w);
    });
    return { known: false, counts: counts, active: active };
  }

  function playingTarget() {
    var exact = toggles();
    if (exact) {
      var own = exact.playing.labels && exact.playing.labels.length ? exact.playing.labels[0] : null;
      return shown(own) ? own : exact.playing;
    }
    var playing = statusControls().filter(function (c) { return c.word === 'Playing'; });
    if (playing.length !== 1) return null;
    var c = playing[0];
    if (shown(c.el)) return c.el;
    var labelled = c.el.labels && c.el.labels.length ? c.el.labels[0] : null;
    return shown(labelled) ? labelled : (shown(c.click) ? c.click : null);
  }

  function classes(el) {
    return typeof el.className === 'string' ? el.className.split(/\s+/).filter(Boolean) : [];
  }

  // One element on the whole page for a selector, inside the open editor; none or several is null.
  function only(selector) {
    var editor = one(SEL.editor);
    var all = document.querySelectorAll(selector);
    if (!shown(editor) || all.length !== 1 || !editor.contains(all[0])) return null;
    return all[0];
  }

  function shownLabel(input) {
    var labels = input.labels ? Array.prototype.slice.call(input.labels).filter(shown) : [];
    if (labels.length === 1) return labels[0];
    return labels.length === 0 && shown(input) ? input : null;
  }

  function checkbox(selector) {
    var el = only(selector);
    return el && el.tagName === 'INPUT' && el.type === 'checkbox' ? el : null;
  }

  function saveTarget() {
    var el = one(SEL.save);
    if (!el) return null;
    var own = el.tagName === 'BUTTON' && classes(el).indexOf('save-log') >= 0;
    if (own) return el;
    var inside = el.querySelectorAll(SEL.saveButton);
    return inside.length === 1 ? inside[0] : el;
  }

  function playType(word) {
    if (SEL.playTypes.indexOf(word) < 0) return null;
    var modal = one(SEL.form.playTypeModal);
    if (!shown(modal)) return null;
    var all = modal.querySelectorAll('#' + word);
    return all.length === 1 && document.querySelectorAll('#' + word).length === 1 ? all[0] : null;
  }

  function toggleTarget(word) {
    if (['playing', 'backlog', 'wishlist'].indexOf(word) < 0) return null;
    var exact = toggles();
    return exact ? shownLabel(exact[word]) : null;
  }

  function ratingTarget(n) {
    if (typeof n !== 'number' || n % 1 !== 0 || n < 1 || n > 10) return null;
    var radio = only('#' + SEL.form.ratingPrefix + n);
    if (!radio || radio.type !== 'radio') return null;
    var labels = document.querySelectorAll("label[for='" + SEL.form.ratingPrefix + n + "']");
    return labels.length === 1 ? labels[0] : null;
  }

  function platformOption(id) {
    if (typeof id !== 'number' || id % 1 !== 0 || id < 1 || id > 9999999) return null;
    var select = only(SEL.form.platform);
    var menu = one(SEL.form.platformMenu);
    if (!select || select.tagName !== 'SELECT' || !menu) return null;
    var index = -1;
    for (var i = 0; i < select.options.length; i++) {
      if (String(select.options[i].value) !== String(id)) continue;
      if (index >= 0) return null;
      index = i;
    }
    if (index < 0) return null;
    var item = document.getElementById(SEL.form.platformOptionPrefix + index);
    if (!item || !menu.contains(item) || item.getAttribute('role') !== 'option') return null;
    var text = function (el) { return String(el.textContent || '').replace(/\s+/g, ' ').trim(); };
    return text(item) === text(select.options[index]) ? item : null;
  }

  function trackingTarget() {
    var el = only(SEL.form.tracking);
    if (!el) return null;
    return el.tagName === 'INPUT' ? shownLabel(el) : el;
  }

  function target(name, a) {
    switch (name) {
      case 'consentDecline': return one(SEL.consentDecline);
      case 'logButton': return one(SEL.logButton);
      case 'journalTab': return one(SEL.journalTab);
      case 'jumpToday': return one(SEL.jumpToday);
      case 'monthPrev': return one(SEL.monthPrev);
      case 'day': return dayCell(a && a.day);
      case 'startLabel': return one(SEL.startLabel);
      case 'update': return one(SEL.update);
      case 'save': return saveTarget();
      case 'playing': return playingTarget();
      case 'statusSelector': return only(SEL.form.statusSelector);
      case 'playType': return playType(a && a.word);
      case 'toggle': return toggleTarget(a && a.word);
      case 'rating': return ratingTarget(a && a.n);
      case 'platformToggle': return only(SEL.form.platformToggle);
      case 'platformOption': return platformOption(a && a.id);
      case 'mastered': { var m = checkbox(SEL.form.mastered); return m ? shownLabel(m) : null; }
      case 'tracking': return trackingTarget();
      case 'spoilers': { var s = checkbox(SEL.form.spoilers); return s ? shownLabel(s) : null; }
      default: return null;
    }
  }

  var DANGER = /(^|[-_])(delete|destroy|remove)([-_]|$)/i;

  function risky(node) {
    var id = String(node.id || '');
    if (SEL.forbidden.indexOf(id) >= 0 || DANGER.test(id)) return true;
    if (String(node.getAttribute('data-method') || '').toLowerCase() === 'delete') return true;
    if (node.getAttribute('data-confirm') !== null) return true;
    return classes(node).some(function (c) { return DANGER.test(c); });
  }

  // The targets of automatic logging, used before the fields were added. Their own words and what
  // they hold are not judged (a log button may well say "Quick log"), so a page that worked before
  // still works; only explicit delete markings on them, around them or where the click lands count.
  var LOGGING = ['consentDecline', 'logButton', 'journalTab', 'jumpToday', 'monthPrev', 'day', 'startLabel', 'update', 'save', 'playing'];

  // A control that is, holds, or sits inside something that deletes or leaves the editor is never a target.
  function dangerous(el, hit, name) {
    var stop = document.body;
    for (var n = el; n && n !== stop; n = n.parentElement) if (risky(n)) return true;
    for (n = hit; n && n !== el && n !== stop; n = n.parentElement) if (risky(n)) return true;
    for (var i = 0; i < SEL.forbidden.length; i++) if (el.querySelector('#' + SEL.forbidden[i])) return true;
    if (LOGGING.indexOf(name) >= 0) return false;
    if (el.querySelector('[data-method], [data-confirm]')) return true;
    return /\b(delete|remove|destroy|new log|quick)\b/i.test(label(el));
  }

  function describe(el) {
    var clean = function (s) { return String(s).replace(/[^A-Za-z0-9_-]/g, '').slice(0, 40); };
    return [clean(el.tagName.toLowerCase()), clean(el.id || '')].concat(classes(el).slice(0, 4).map(clean));
  }

  function rect(a) {
    var name = a && a.name;
    var el = target(name, a);
    if (!el) return { found: false, why: 'missing' };
    if (dangerous(el, null, name)) return { found: false, why: 'forbidden' };
    if (!shown(el)) return { found: false, why: 'hidden' };
    el.scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'instant' });
    var r = el.getBoundingClientRect();
    var x = r.left + r.width / 2;
    var y = r.top + r.height / 2;
    var hit = document.elementFromPoint(x, y);
    if (!hit) return { found: false, why: 'outside' };
    if (hit !== el && !el.contains(hit)) return { found: false, why: 'covered', by: describe(hit) };
    if (dangerous(el, hit, name)) return { found: false, why: 'forbidden' };
    return {
      found: true,
      x: x,
      y: y,
      w: r.width,
      h: r.height,
      vw: window.innerWidth,
      vh: window.innerHeight
    };
  }

  function probe() {
    var root = one(SEL.consentRoot);
    var consent = 'none';
    if (shown(root)) consent = shown(one(SEL.consentDecline)) ? 'decline' : 'blocked';
    var link = one(SEL.welcomeUser);
    var user = null;
    if (link) {
      var m = /^\/u\/([A-Za-z0-9_.-]{1,40})\/?$/.exec(link.getAttribute('href') || '');
      user = m ? m[1] : null;
    }
    return {
      genuine: !!one(SEL.genuine),
      consent: consent,
      signedIn: !!link,
      user: user,
      login: !!one(SEL.login),
      path: String(location.pathname).slice(0, 200),
      visible: String(document.visibilityState),
      ready: String(document.readyState)
    };
  }

  function game() {
    var links = [];
    document.querySelectorAll(SEL.baseLink).forEach(function (a) {
      var href = a.getAttribute('href') || '';
      if (links.length < 3 && /^\/games\/[a-z0-9-]{1,100}\/?$/.test(href)) links.push(href);
    });
    return { logButton: shown(one(SEL.logButton)), baseLinks: links };
  }

  function editor() {
    var started = one(SEL.startedOn);
    var value = '';
    if (started) value = 'value' in started ? String(started.value || '') : String(started.textContent || '');
    return {
      open: shown(one(SEL.editor)),
      filled: shown(one(SEL.journalTab)) && !!one(SEL.save),
      startedOnEmpty: !!started && value.trim() === '',
      status: statusRead()
    };
  }

  function calendar(a) {
    var day = a && a.day;
    var cell = dayCell(day);
    var earlier = false;
    var any = false;
    var months = [];
    var entries = [];
    document.querySelectorAll(SEL.anyDay).forEach(function (td) {
      var d = td.getAttribute('data-date') || '';
      if (!DAY.test(d)) return;
      var month = d.slice(0, 7);
      if (months.indexOf(month) < 0) months.push(month);
      if (one(SEL.event, td)) {
        any = true;
        if (entries.length < 62) entries.push(d);
        if (typeof day === 'string' && d < day) earlier = true;
      }
    });
    return {
      entryDays: entries,
      ready: shown(one(SEL.anyDay)),
      month: months.length === 1 ? months[0] : null,
      anyEntry: any,
      target: shown(cell),
      targetEntry: !!(cell && one(SEL.event, cell)),
      earlierEntry: earlier
    };
  }

  function watch() {
    var state = window[LOADS];
    if (!state) {
      state = { n: 0, ok: true };
      Object.defineProperty(window, LOADS, { value: state });
      try {
        new PerformanceObserver(function (list) {
          list.getEntries().forEach(function (e) {
            if (String(e.name).indexOf(SEL.dialogRequest) >= 0) state.n++;
          });
        }).observe({ type: 'resource', buffered: true });
      } catch (e) {
        state.ok = false;
      }
    }
    return { loads: state.n, ok: state.ok };
  }

  function dialog() {
    var root = one(SEL.dialog);
    var box = one(SEL.startBox);
    var hours = one(SEL.hours);
    var minutes = one(SEL.minutes);
    var state = window[LOADS];
    return {
      open: shown(root) && !!hours && !!minutes,
      hours: hours ? String(hours.value || '').slice(0, 10) : '',
      minutes: minutes ? String(minutes.value || '').slice(0, 10) : '',
      startPresent: !!box,
      startDisabled: !!(box && box.disabled),
      startChecked: !!(box && box.checked),
      loads: state ? state.n : 0
    };
  }

  var TYPED = {
    startedOn: SEL.startedOn,
    finishedOn: SEL.form.finishedOn,
    playedHours: SEL.form.playedHours,
    playedMinutes: SEL.form.playedMinutes,
    finishedHours: SEL.form.finishedHours,
    finishedMinutes: SEL.form.finishedMinutes,
    review: SEL.form.review
  };

  function typed(field) {
    if (!Object.prototype.hasOwnProperty.call(TYPED, field)) return null;
    var el = only(TYPED[field]);
    if (!el || el.disabled || el.readOnly || (el.tagName !== 'INPUT' && el.tagName !== 'TEXTAREA')) return null;
    return shown(el) ? el : null;
  }

  function clear(a) {
    var field = a && a.field;
    var el;
    if (field === 'hours' || field === 'minutes') {
      el = one(field === 'hours' ? SEL.hours : SEL.minutes);
      if (!el || !shown(one(SEL.dialog))) return { ok: false };
    } else {
      el = typed(field);
      if (!el) return { ok: false };
    }
    el.focus();
    el.value = '';
    el.dispatchEvent(new Event('input', { bubbles: true }));
    return { ok: document.activeElement === el };
  }

  function leave(a) {
    var el = typed(a && a.field);
    if (!el || document.activeElement !== el) return { ok: false };
    el.blur();
    return { ok: document.activeElement !== el };
  }

  function text(selector, max) {
    var el = only(selector);
    if (!el || (el.tagName !== 'INPUT' && el.tagName !== 'TEXTAREA')) return null;
    // Counted in characters, as GameLobbies counts them, not in UTF-16 units.
    var chars = Array.from(String(el.value || ''));
    var read = { value: chars.slice(0, max).join(''), locked: !!(el.disabled || el.readOnly) };
    if (chars.length > max) read.cut = true;
    return read;
  }

  function box(selector) {
    var el = checkbox(selector);
    return el ? { on: !!el.checked, locked: !!el.disabled } : null;
  }

  function logs() {
    var list = only(SEL.form.logs);
    if (!list) return null;
    var ids = [];
    var buttons = list.querySelectorAll(SEL.form.logButton);
    buttons.forEach(function (b) {
      var id = String(b.getAttribute('playthrough_id') || '');
      if (ids.length < 20) ids.push(/^\d{1,12}$/.test(id) ? id : '');
    });
    var current = only(SEL.form.currentLog);
    var value = current ? String(current.value || '') : '';
    return { count: buttons.length, ids: ids, current: /^\d{1,12}$/.test(value) ? value : '' };
  }

  function hiddenValue(selector, max) {
    var el = only(selector);
    return el && el.tagName === 'INPUT' ? String(el.value || '').slice(0, max + 1) : '';
  }

  // How the start date's picker says it writes a date, if it says so.
  function dateHint() {
    var el = only(SEL.startedOn);
    if (!el || el.tagName !== 'INPUT') return '';
    return String(el.getAttribute('data-date-format') || el.getAttribute('placeholder') || '').slice(0, 21);
  }

  function playStatus() {
    var exact = toggles();
    if (!exact) return null;
    var lab = only(SEL.form.playLabel);
    var words = lab ? classes(lab).filter(function (c) { return SEL.playTypes.indexOf(c) >= 0; }) : [];
    return {
      played: !!exact.played.checked,
      playing: !!exact.playing.checked,
      backlog: !!exact.backlog.checked,
      wishlist: !!exact.wishlist.checked,
      word: words.length === 1 ? words[0] : '',
      input: hiddenValue(SEL.form.statusInput, 20),
      selector: !!only(SEL.form.statusSelector)
    };
  }

  function rating() {
    var value = 0;
    var checked = 0;
    var locked = false;
    for (var n = 0; n <= 10; n++) {
      var radio = only('#' + SEL.form.ratingPrefix + n);
      if (!radio || radio.type !== 'radio') return null;
      locked = locked || !!radio.disabled;
      if (radio.checked) { value = n; checked++; }
    }
    return checked > 1 ? null : { value: value, locked: locked };
  }

  function platform() {
    var select = only(SEL.form.platform);
    if (!select || select.tagName !== 'SELECT') return null;
    var options = [];
    var selected = [];
    var other = false;
    for (var i = 0; i < select.options.length; i++) {
      var o = select.options[i];
      var v = String(o.value);
      if (/^\d{1,7}$/.test(v)) {
        if (options.length < 400) options.push(Number(v));
        if (o.selected && selected.length < 5) selected.push(Number(v));
      } else if (o.selected && v !== '') {
        other = true;
      }
    }
    return {
      options: options,
      selected: selected,
      other: other,
      multiple: !!select.multiple,
      locked: !!select.disabled,
      menu: shown(one(SEL.form.platformMenu))
    };
  }

  function fields() {
    var editor = one(SEL.editor);
    var main = only(SEL.form.main);
    if (!shown(editor) || !main || !shown(main)) return { open: shown(editor), main: false };
    var tracking = only(SEL.form.tracking);
    var expanded = only(SEL.form.trackingOpen);
    return {
      open: true,
      main: true,
      logs: logs(),
      status: playStatus(),
      statusMenu: shown(one(SEL.form.playTypeModal)),
      rating: rating(),
      dateHint: dateHint(),
      startedOn: text(SEL.startedOn, 40),
      finishedOn: text(SEL.form.finishedOn, 40),
      platform: platform(),
      mastered: box(SEL.form.mastered),
      tracking: tracking ? { open: !!expanded && shown(expanded) } : null,
      playedHours: text(SEL.form.playedHours, 10),
      playedMinutes: text(SEL.form.playedMinutes, 10),
      finishedHours: text(SEL.form.finishedHours, 10),
      finishedMinutes: text(SEL.form.finishedMinutes, 10),
      syncSessions: box(SEL.form.syncSessions),
      review: text(SEL.form.review, 20000),
      spoilers: box(SEL.form.spoilers)
    };
  }

  function structure() {
    var editor = one(SEL.editor);
    var out = [];
    var form = { method: false, actionId: false, remove: false };
    if (!editor) return { items: out, form: form };
    var f = editor.querySelector('form');
    if (f) {
      form.method = !!f.querySelector('input[type="hidden"][name="_method"]');
      form.actionId = /\/\d+\/?$/.test(String(f.getAttribute('action') || '').split('?')[0]);
    }
    editor.querySelectorAll(SEL.controls).forEach(function (el) {
      var word = label(el).toLowerCase();
      if (el.getAttribute('data-method') === 'delete' || word === 'delete' || word === 'delete log') form.remove = true;
    });
    var clean = function (s) { return String(s).replace(/[^A-Za-z0-9_-]/g, '').slice(0, 40); };
    editor.querySelectorAll(SEL.controls + ', select, [data-status], [data-play-type]').forEach(function (el) {
      if (out.length >= 60) return;
      var classes = typeof el.className === 'string' ? el.className.split(/\s+/).filter(Boolean).slice(0, 8).map(clean) : [];
      var attrs = [];
      for (var i = 0; i < el.attributes.length && attrs.length < 12; i++) {
        var n = el.attributes[i].name;
        if (n !== 'id' && n !== 'class') attrs.push(clean(n));
      }
      out.push({ tag: clean(el.tagName.toLowerCase()), id: clean(el.id || ''), classes: classes, attrs: attrs });
    });
    return { items: out, form: form };
  }

  try {
    switch (op) {
      case 'probe': return probe();
      case 'rect': return rect(arg);
      case 'game': return game();
      case 'editor': return editor();
      case 'calendar': return calendar(arg);
      case 'watch': return watch();
      case 'dialog': return dialog();
      case 'clear': return clear(arg);
      case 'leave': return leave(arg);
      case 'fields': return fields();
      case 'structure': return structure();
      default: return { error: 'op' };
    }
  } catch (e) {
    return { error: 'script' };
  }
})
