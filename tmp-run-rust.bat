@echo off
cd /d "C:\Users\Administrator\Documents\project\rust\cored-backend-in-rust"
target\debug\cored-backend-in-rust.exe serve --port 8001 > rust-server.log 2>&1
