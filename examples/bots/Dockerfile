# Runs one of the example bots. Build:  docker build -t s2m-bots examples/bots
# Run:   docker run -e S2M_BOT_URL=ws://server:9988 -e S2M_BOT_TOKEN=s2mbot_... s2m-bots music_bot.py
FROM python:3.12-slim
RUN apt-get update && apt-get install -y --no-install-recommends ffmpeg && rm -rf /var/lib/apt/lists/* \
    && pip install --no-cache-dir websockets yt-dlp
WORKDIR /bots
COPY *.py ./
ENTRYPOINT ["python", "-u"]
CMD ["welcome_bot.py"]
