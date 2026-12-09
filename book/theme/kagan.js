(function () {
    var coal = document.getElementById("mdbook-theme-coal");
    if (coal) coal.textContent = "Dark";
    var light = document.getElementById("mdbook-theme-light");
    if (light) light.textContent = "Light";
    [
        "mdbook-theme-default_theme",
        "mdbook-theme-rust",
        "mdbook-theme-navy",
        "mdbook-theme-ayu",
    ].forEach(function (id) {
        var el = document.getElementById(id);
        if (el && el.parentElement) el.parentElement.remove();
    });

    // The browser's own bar wears the sky the book is on: #0b1118 or #e6e0d3.
    var meta = document.querySelector('meta[name="theme-color"]');
    if (meta) {
        var paint = function () {
            meta.setAttribute(
                "content",
                document.documentElement.classList.contains("light") ? "#e6e0d3" : "#0b1118"
            );
        };
        paint();
        new MutationObserver(paint).observe(document.documentElement, {
            attributes: true,
            attributeFilter: ["class"],
        });
    }
})();
