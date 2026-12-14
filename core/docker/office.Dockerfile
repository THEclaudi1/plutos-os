# Office fidelity harness image. Build from the repository root:
#   docker build -f core/docker/office.Dockerfile -t pikko-office .
#   docker run --rm --network none -v "$PWD":/src -w /src pikko-office \
#       core/fidelity/run.sh core/fidelity/stub-exporter.sh
# The network is used at build time only (apt, NuGet); the run needs none.
FROM ubuntu:26.04

ENV DEBIAN_FRONTEND=noninteractive DOTNET_NOLOGO=1 DOTNET_CLI_TELEMETRY_OPTOUT=1 \
    DOTNET_SKIP_FIRST_TIME_EXPERIENCE=1
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates dotnet-sdk-10.0 \
      libreoffice-writer libreoffice-calc libreoffice-impress \
      python3 poppler-utils \
      fonts-liberation fonts-crosextra-carlito fonts-crosextra-caladea \
      fonts-noto-core fonts-lohit-taml \
 && rm -rf /var/lib/apt/lists/*

# Restore DocumentFormat.OpenXml 3.5.1 into the global package cache now, so a run needs no network.
COPY core/fidelity/check_ooxml/ /opt/pikko/check_ooxml_restore/
RUN dotnet restore /opt/pikko/check_ooxml_restore/OpenXmlCheck.csproj \
 && rm -rf /opt/pikko/check_ooxml_restore

WORKDIR /src
ENTRYPOINT ["bash"]
