(function () {
  try {
    var root = document.documentElement
    // Official larry-ui Taobao Commerce skin is Light-only (supportedModes: ['light'])
    root.dataset.skin = 'taobao'
    root.dataset.theme = 'light'
    root.classList.remove('dark')
  } catch (e) {}
})()
