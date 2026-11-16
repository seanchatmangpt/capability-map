
import json
import subprocess
import os
import sys

def scan_all(limit=None):
    manifest_path = '/Users/sac/capability-map/.cpmp/portfolio-manifest.json'
    with open(manifest_path, 'r') as f:
        manifest = json.load(f)
    
    projects = manifest['projects']
    if limit:
        projects = projects[:limit]
    
    for i, project in enumerate(projects):
        path = project['path']
        project_name = os.path.basename(path)
        if not project_name: project_name = "root"
        
        # Unique name
        scan_id = f"{project_name}_{i}"
        out_dir = f'/Users/sac/capability-map/.cpmp/scans/{scan_id}'
        
        print(f"Scanning {path} ({i+1}/{len(projects)})...")
        cmd = ['./target/release/cpmp', 'computer', 'discover', path, '--out', out_dir]
        try:
            subprocess.run(cmd, check=True, capture_output=True)
        except subprocess.CalledProcessError as e:
            print(f"Error scanning {path}: {e}")
            
if __name__ == "__main__":
    limit = int(sys.argv[1]) if len(sys.argv) > 1 else None
    scan_all(limit)
