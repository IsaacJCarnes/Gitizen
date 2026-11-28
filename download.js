// Windows is the only platform offered for now. The button links straight to the
// v1.0.0 installer; this script moves it to a newer release's installer when one exists,
// and tells macOS and Linux visitors that their builds aren't out yet.
(function () {
  var REPO = "IsaacJCarnes/Gitizen";
  var primary = document.getElementById("dl-primary");
  var version = document.getElementById("dl-version");
  var notes = document.getElementById("dl-notes");
  var platforms = document.getElementById("dl-platforms");

  var p = (navigator.userAgentData && navigator.userAgentData.platform) || navigator.platform || navigator.userAgent;
  var os = /mac|iphone|ipad/i.test(p) ? "macOS" : /linux|x11|cros/i.test(p) && !/android/i.test(p) ? "Linux" : null;
  if (os) {
    platforms.textContent = "You're on " + os + ": Gitizen is Windows only for now. macOS and Linux builds are coming once they've been tested.";
    platforms.classList.add("highlight");
  }

  fetch("https://api.github.com/repos/" + REPO + "/releases/latest", {
    headers: { Accept: "application/vnd.github+json" }
  })
    .then(function (r) {
      if (!r.ok) throw new Error("http " + r.status);
      return r.json();
    })
    .then(function (release) {
      var assets = release.assets || [];
      var exe = assets.filter(function (a) { return /x64-setup\.exe$/i.test(a.name); })[0];
      if (!exe) return; // Keep the v1.0.0 link.
      primary.href = exe.browser_download_url;
      if (release.tag_name) version.textContent = release.tag_name + " · 64-bit installer";
      if (release.html_url) notes.href = release.html_url;
    })
    .catch(function () {
      // Offline or rate limited: the v1.0.0 link still works.
    });
})();
