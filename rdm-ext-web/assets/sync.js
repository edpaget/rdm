(function () {
  "use strict";

  // Names, paths and details come from others, so they are only ever set as
  // text.

  // Why it is not known whether an operation happened.
  function unknown(text) {
    var err = new Error(text);
    err.unknown = true;
    return err;
  }

  // Runs plan-repo operation `op` on remote `remote`; its output, or an Error
  // to show. Only the server's own answer says what is known to have happened,
  // also when it stopped a push that the remote may have taken: one a proxy
  // made up, or none, does not.
  function call(op, remote) {
    return fetch("/ops/" + op, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        "Accept": "application/json",
      },
      body: JSON.stringify({ name: remote }),
    }).then(function (res) {
      return res.json().catch(function () { return null; }).then(function (answer) {
        if (res.ok && answer) return answer.output;
        if (!res.ok && answer && (answer.detail || answer.title)) {
          throw new Error(answer.detail || answer.title);
        }
        throw unknown("The server's answer did not arrive (status " + res.status + ").");
      });
    }, function () {
      throw unknown("The server did not answer.");
    });
  }

  // Whether `field` holds something else than the page was loaded with.
  function edited(field) {
    if (field.tagName === "SELECT") {
      var options = Array.from(field.options);
      var given = field.multiple || options.some(function (option) { return option.defaultSelected; });
      return options.some(function (option, at) {
        return option.selected !== (given ? option.defaultSelected : at === 0);
      });
    }
    if (field.type === "checkbox" || field.type === "radio") {
      return field.checked !== field.defaultChecked;
    }
    return field.value !== field.defaultValue;
  }

  function start(line) {
    function part(name) { return line.querySelector("[data-rdm-" + name + "]"); }

    var remote = line.getAttribute("data-rdm-remote");
    var state = part("sync-state");
    var controls = part("sync-controls");
    var outcome = part("sync-outcome");
    var buttons = { fetch: part("fetch"), pull: part("pull"), push: part("push") };
    var names = Object.keys(buttons);

    function say(text) { outcome.textContent = text; }

    // The line as the server writes it, for what is known now.
    function redraw(sync) {
      var name = document.createElement("code");
      if (sync) {
        name.textContent = remote + "/" + sync.branch;
        state.replaceChildren(name, ": " + sync.ahead + " ahead, " + sync.behind +
          " behind, as of the last fetch");
      } else {
        name.textContent = remote;
        state.replaceChildren("How far this is from ", name, " is not known yet");
      }
    }

    // Runs `remote.<name>`, with every button disabled so that one press is
    // one request, and says what came of it.
    function run(name, doing, report) {
      function busy(on) { names.forEach(function (each) { buttons[each].disabled = on; }); }
      busy(true);
      say(doing + "…");
      call("remote." + name, remote).then(function (done) {
        redraw(done.sync);
        report(done);
      }).catch(function (err) {
        say(err.unknown
          ? err.message + " The " + name + " may still have happened, or still be running: " +
            "reload the page to see."
          : err.message);
      }).then(function () { busy(false); });
    }

    buttons.fetch.addEventListener("click", function () {
      run("fetch", "Fetching from " + remote, function () {
        say("Fetched from " + remote + ".");
      });
    });

    buttons.push.addEventListener("click", function () {
      run("push", "Pushing to " + remote, function (done) {
        var there = done.remote + "/" + done.branch;
        say(done.changed
          ? "Pushed " + done.commits_pushed + " commit(s) to " + there + "."
          : there + " already has every commit.");
      });
    });

    buttons.pull.addEventListener("click", function () {
      run("pull", "Pulling from " + remote, function (done) {
        var there = done.remote + "/" + done.branch;
        if (done.conflict) {
          var documents = done.conflicted.map(function (file) {
            return file.kind ? file.kind + "/" + file.id + " (" + file.path + ")" : file.path;
          });
          say("Both sides changed the same documents, so nothing was changed here: " +
            documents.join(", ") + ". To resolve it, run `rdm remote pull " + remote +
            "` at the server's shell, then `rdm resolve <file>` for each.");
          return;
        }
        if (!done.changed) {
          say("Already up to date with " + there + ".");
          return;
        }
        // The page still shows the text from before, and would save it back
        // over what was pulled.
        var fields = Array.from(document.querySelectorAll("input, textarea, select"));
        if (fields.some(edited)) {
          say("Pulled from " + there + ". This page still shows what was there before. Copy " +
            "what you typed, and reload the page before you save anything: saving now could put " +
            "the old text back over what was pulled.");
          return;
        }
        say("Pulled from " + there + ".");
        window.location.reload();
      });
    });

    controls.hidden = false;
  }

  document.addEventListener("DOMContentLoaded", function () {
    var line = document.querySelector("[data-rdm-sync]");
    if (line) start(line);
  });
})();
