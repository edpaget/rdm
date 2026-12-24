(function () {
  "use strict";

  // Paths, details and commit ids come from others, so they are only ever
  // set as text.

  // Runs plan-repo operation `op` on `input`; its output, or an Error to show.
  function call(op, input) {
    return fetch("/ops/" + op, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        "Accept": "application/json",
      },
      body: JSON.stringify(input),
    }).then(function (res) {
      if (res.ok) return res.json().then(function (answer) { return answer.output; });
      return res.json().catch(function () { return null; }).then(function (problem) {
        throw new Error((problem && (problem.detail || problem.title)) || "Error " + res.status);
      });
    }, function () {
      throw new Error("The server could not be reached.");
    });
  }

  function start(banner) {
    function part(name) { return banner.querySelector("[data-rdm-" + name + "]"); }

    var files = part("files");
    var count = part("count");
    var list = part("list");
    var controls = part("controls");
    var form = part("commit");
    var message = part("message");
    var discard = part("discard");
    var confirmation = part("confirm");
    var really = part("discard-confirm");
    var keep = part("keep");
    var outcome = part("outcome");
    var buttons = [part("commit-button"), discard, really, keep];

    function say(text) { outcome.textContent = text; }

    // The confirmation takes the place of the controls while it is asked for.
    function ask(on) {
      confirmation.hidden = !on;
      controls.hidden = on;
    }

    function show(uncommitted) {
      count.textContent = uncommitted.length + " uncommitted file(s)";
      really.textContent = "Discard " + uncommitted.length + " file(s)";
      list.replaceChildren.apply(list, uncommitted.map(function (file) {
        var row = document.createElement("li");
        var change = document.createElement("span");
        var path = document.createElement("code");
        change.className = "uncommitted-change";
        change.textContent = file.change;
        path.textContent = file.path;
        row.append(change, " ", path);
        return row;
      }));
      files.hidden = uncommitted.length === 0;
      controls.hidden = uncommitted.length === 0;
    }

    function redraw() {
      return call("repo.status", {}).then(function (status) {
        show(status.changes.user);
        return status.changes.user;
      });
    }

    // Says what an action that worked did, then redraws the list. The action
    // is done, whether or not the list can be read again.
    function report(text) {
      say(text);
      return redraw().catch(function () {
        say(text + " The list could not be refreshed.");
      });
    }

    // Runs `action`, with every button disabled so that one press is one
    // request, and says why when it fails.
    function run(action) {
      function busy(on) { buttons.forEach(function (button) { button.disabled = on; }); }
      busy(true);
      say("");
      action().catch(function (err) {
        ask(false);
        say(err.message);
      }).then(function () {
        busy(false);
        // The button pressed is hidden now.
        if (!confirmation.hidden) keep.focus();
      });
    }

    form.addEventListener("submit", function (event) {
      event.preventDefault();
      var text = message.value.trim();
      run(function () {
        return call("repo.commit", text ? { message: text } : {}).then(function (done) {
          var left = done.skipped.length
            ? " Not committed, no longer on disk: " + done.skipped.join(", ") + "."
            : "";
          if (!done.commit) {
            return report(left ? "Nothing was committed." + left : "Nothing was left to commit.");
          }
          var landed = done.changes.user.filter(function (file) {
            return done.skipped.indexOf(file.path) === -1;
          });
          message.value = "";
          // No reload: it could lose an edit being typed.
          return report("Committed " + landed.length + " file(s) as " + done.commit.slice(0, 12) +
            ". Reload the page to see their new dates." + left);
        });
      });
    });

    discard.addEventListener("click", function () {
      run(function () {
        return redraw().then(function (uncommitted) {
          if (uncommitted.length === 0) {
            say("Nothing is left to discard.");
            return;
          }
          ask(true);
        });
      });
    });

    keep.addEventListener("click", function () {
      ask(false);
      discard.focus();
    });

    really.addEventListener("click", function () {
      run(function () {
        return call("repo.discard", { force: true }).then(function (done) {
          ask(false);
          if (done.changes.user.length === 0) {
            show([]);
            say("Nothing is left to discard.");
            return;
          }
          var text = "Discarded " + done.restored.length + " file(s).";
          if (done.skipped.length) {
            // No reload: it would lose the names of the files that are left.
            return report(text + " Left in place, changed by another session: " +
              done.skipped.join(", ") + ". Reload the page before you edit it.");
          }
          say(text);
          // The page still shows the discarded text, and would save it back.
          window.location.reload();
        });
      });
    });

    controls.hidden = false;
  }

  document.addEventListener("DOMContentLoaded", function () {
    var banner = document.querySelector("[data-rdm-uncommitted]");
    if (banner) start(banner);
  });
})();
