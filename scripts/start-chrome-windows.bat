@echo off
chcp 936 >nul
setlocal
set "CDP_PORT=9222"
set "MOCK_PORT=8765"
set "ROOT=%~dp0.."

REM 启动后自动打开的页面地址：
REM   - 不传参数时，默认启动本地「审核测试服务」并打开模拟审核页
REM   - 传参可临时指定真实审核页，例如：
REM       start-chrome-windows.bat "https://example.com/review"
REM   - 改为固定审核页：把下面的 DEFAULT_URL 换成审核页 URL 即可
set "DEFAULT_URL=http://127.0.0.1:%MOCK_PORT%/debug/mock-review-page.html"

REM 查找 review-guard.exe（本目录，或上级 dist 目录）
set "EXE="
if exist "%~dp0review-guard.exe" set "EXE=%~dp0review-guard.exe"
if not defined EXE if exist "%~dp0..\dist\review-guard.exe" set "EXE=%~dp0..\dist\review-guard.exe"

REM 浏览器用户目录与程序自动启动时使用的一致（review-guard.exe 同目录下的 chrome-profile）
set "PROFILE="
if defined EXE for %%I in ("%EXE%") do set "PROFILE=%%~dpIchrome-profile"
if not defined PROFILE set "PROFILE=%~dp0..\chrome-profile"

REM 启动本地审核测试服务（若尚未运行）
if not defined EXE goto :skip_service
curl -s -m 1 "http://127.0.0.1:%MOCK_PORT%/api/ping" 2>nul | findstr /C:"OK" >nul
if not errorlevel 1 (
  echo [测试服务] 已在运行: http://127.0.0.1:%MOCK_PORT%
  goto :service_done
)
echo [测试服务] 正在启动本地审核测试服务...
start "审核测试服务" /min "%EXE%" --mock-server %MOCK_PORT%
set "MOCK_READY="
for /L %%i in (1,1,20) do (
  if not defined MOCK_READY curl -s -m 1 "http://127.0.0.1:%MOCK_PORT%/api/ping" 2>nul | findstr /C:"OK" >nul && set "MOCK_READY=1"
  if not defined MOCK_READY ping -n 2 127.0.0.1 >nul
)
if defined MOCK_READY (
  echo [测试服务] 已启动: http://127.0.0.1:%MOCK_PORT%
) else (
  echo [警告] 测试服务未能启动（端口 %MOCK_PORT% 可能被占用，或 exe 无法运行）
  echo         将改用本地静态文件打开，任务数据不会跨刷新保留
  set "DEFAULT_URL=file:///%ROOT:\=/%/debug/mock-review-page.html"
)
goto :service_done

:skip_service
echo [警告] 没找到 review-guard.exe，无法启动测试服务，改用本地静态文件打开
set "DEFAULT_URL=file:///%ROOT:\=/%/debug/mock-review-page.html"

:service_done

REM 默认打开上面配置的页面；命令行传参可临时覆盖
set "START_URL="
if not "%~1"=="" set "START_URL=%~1"
if not defined START_URL set "START_URL=%DEFAULT_URL%"

REM 自动查找 Chrome / Edge
set "BROWSER="
if exist "%ProgramFiles%\Google\Chrome\Application\chrome.exe" set "BROWSER=%ProgramFiles%\Google\Chrome\Application\chrome.exe"
if not defined BROWSER if exist "%ProgramFiles(x86)%\Google\Chrome\Application\chrome.exe" set "BROWSER=%ProgramFiles(x86)%\Google\Chrome\Application\chrome.exe"
if not defined BROWSER if exist "%LocalAppData%\Google\Chrome\Application\chrome.exe" set "BROWSER=%LocalAppData%\Google\Chrome\Application\chrome.exe"
if not defined BROWSER if exist "%ProgramFiles%\Microsoft\Edge\Application\msedge.exe" set "BROWSER=%ProgramFiles%\Microsoft\Edge\Application\msedge.exe"
if not defined BROWSER if exist "%ProgramFiles(x86)%\Microsoft\Edge\Application\msedge.exe" set "BROWSER=%ProgramFiles(x86)%\Microsoft\Edge\Application\msedge.exe"
if not defined BROWSER (
  echo [失败] 没有找到 Chrome 或 Edge，请手动把浏览器路径写入本脚本。
  pause
  exit /b 1
)

echo 浏览器  : %BROWSER%
echo 调试端口: %CDP_PORT%
echo 用户目录: %PROFILE%
if not exist "%PROFILE%" mkdir "%PROFILE%"

REM 注意：整条启动命令必须写在一行内，不能靠 ^ 续行
if defined START_URL (
  echo 目标页面: %START_URL%
  start "" "%BROWSER%" --remote-debugging-port=%CDP_PORT% --user-data-dir="%PROFILE%" --no-first-run --no-default-browser-check "%START_URL%"
) else (
  echo 目标页面: 未设置，浏览器将停在新标签页
  start "" "%BROWSER%" --remote-debugging-port=%CDP_PORT% --user-data-dir="%PROFILE%" --no-first-run --no-default-browser-check
)

echo 已发出启动命令，正在等待调试端口就绪，最多 15 秒...
set "READY="
for /L %%i in (1,1,15) do (
  if not defined READY curl -s -m 1 http://127.0.0.1:%CDP_PORT%/json/version >nul 2>&1 && set "READY=1"
  if not defined READY ping -n 2 127.0.0.1 >nul
)
if defined READY (
  echo [成功] 调试端口已开启: http://127.0.0.1:%CDP_PORT%/json/version
) else (
  echo [失败] %CDP_PORT% 端口未开启。常见原因：
  echo   1. 浏览器立刻退出或没打开窗口
  echo   2. 端口 %CDP_PORT% 被其他程序占用，可把本脚本和 config.toml 的 cdp_port 一起改掉
  echo   3. 用管理员身份运行了本脚本，普通权限即可，无需管理员
)
echo.
echo 请在弹出的浏览器窗口里保持模拟审核页打开（真实使用时在其中手动登录审核系统）。
echo 模拟审核页数据由「审核测试服务」提供：任务每 30 到 60 秒自动新增，刷新页面即可看到。
echo 任务栏里最小化的「审核测试服务」窗口就是测试服务，请勿关闭（关闭即停止）。
pause
