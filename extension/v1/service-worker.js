chrome.action.onClicked.addListener(async () => {
  try {
    await chrome.tabs.create({
      url: chrome.runtime.getURL('data/client/index.html')
    });
  } catch (error) {
    console.error('Could not open the VNC client tab:', error);
  }
});
